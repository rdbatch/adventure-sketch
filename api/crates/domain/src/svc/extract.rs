//! Image extraction: one image in, validated form values out. Nothing about the image or the result is stored.
use super::app::*;
use crate::error::{ApiError, ApiResult};
use crate::extract::{form_schema, sanitize, ImageType, MAX_IMAGE_BYTES};
use crate::ground::{ground, Seen};
use crate::store::StoreError;
use crate::validate;
use std::collections::BTreeMap;

/// Extractions per user and UTC day.
pub const DAILY_EXTRACTIONS: u64 = 30;
/// Model spend for all users together per UTC day, in millionths of a US dollar ($10). At the cap the API answers 503
/// until the next UTC day.
pub const DAILY_BUDGET_MICROS: u64 = 10_000_000;

/// Failed calls given back to a user per UTC day (see `extract_form`).
pub const DAILY_REFUNDS: u64 = 5;

/// Row `EXTRACTSPEND/<YYYY-MM-DD>`: the day's model spend in millionths of a dollar.
const SPEND_PK: &str = "EXTRACTSPEND";

impl App {
    /// `content_type` is the request header value. Checks run before the daily counter is touched and before
    /// the model is called: form, type, size, signature.
    pub async fn extract_form(
        &self,
        user_id: &str,
        form: &str,
        bytes: &[u8],
        content_type: Option<&str>,
        near: Option<&str>,
    ) -> ApiResult<BTreeMap<String, String>> {
        let schema = form_schema(form).ok_or(ApiError::NotFound)?;
        let near = match near {
            Some(v) => validate::parse_date(v)
                .ok_or_else(|| ApiError::bad("near must be a date (YYYY-MM-DD)"))?,
            None => self.now().date_naive(),
        };
        let kind = content_type
            .and_then(ImageType::from_content_type)
            .ok_or_else(|| ApiError::bad("Content-Type must be image/png or image/jpeg"))?;
        if bytes.is_empty() {
            return Err(ApiError::bad("image is empty"));
        }
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err(ApiError::PayloadTooLarge);
        }
        if !kind.matches(bytes) {
            return Err(ApiError::bad("image does not match its Content-Type"));
        }
        let day = self.now().format("%Y-%m-%d").to_string();
        let ttl = self.now().timestamp() + 2 * 86_400;
        let user_pk = format!("EXTRACT#{user_id}");
        let add = |pk: &str, field: &str, delta: i64, max: Option<u64>| {
            let max = max.map(|m| i64::try_from(m).unwrap_or(i64::MAX));
            let (pk, field, day) = (pk.to_string(), field.to_string(), day.clone());
            async move { self.store.add(&pk, &day, &field, delta, max, ttl).await }
        };
        let capped = |r: Result<i64, StoreError>, e: ApiError| match r {
            Ok(_) => Ok(()),
            Err(StoreError::ConditionFailed) => Err(e),
            Err(other) => Err(ApiError::from(other)),
        };
        // 1. The user's daily allowance (atomic add, refused at the cap).
        capped(
            add(&user_pk, "count", 1, Some(DAILY_EXTRACTIONS)).await,
            ApiError::RateLimited,
        )?;
        // 2. Reserve the most one call can cost against the shared daily budget, so parallel calls cannot all
        //    start just under the cap. The reservation is corrected to the real cost afterwards.
        let reserve = i64::try_from(self.extractor.max_cost_micros()).unwrap_or(i64::MAX);
        if let Err(e) = capped(
            add(SPEND_PK, "micros", reserve, Some(DAILY_BUDGET_MICROS)).await,
            ApiError::Unavailable,
        ) {
            let _ = add(&user_pk, "count", -1, None).await;
            return Err(e);
        }
        let outcome = self.extractor.extract(&schema, bytes, kind).await;
        // 3. Settle the spend. Unknown cost (the call failed before Bedrock reported usage): keep the reservation.
        let (raw, cost) = match outcome {
            // Only values printed in the image are kept: the model may add what it believes, OCR cannot.
            Ok(done) => (
                Some(ground(&schema, &done.value, &Seen::new(&done.seen))),
                Some(done.cost_micros),
            ),
            Err(failed) => (None, failed.cost_micros),
        };
        if let Some(c) = cost {
            let delta = i64::try_from(c).unwrap_or(i64::MAX).saturating_sub(reserve);
            // Best effort: if this write fails, the reservation stays counted, so the cap only errs high.
            if delta != 0 {
                let _ = add(SPEND_PK, "micros", delta, None).await;
            }
        }
        match raw {
            Some(raw) => Ok(sanitize(&schema, &raw, near)),
            None => {
                // 4. A failed call that used no tokens (or whose cost is unknown, such as a timeout) is not the
                //    user's extraction: give the slot back, at most DAILY_REFUNDS times a day, so failures cannot
                //    become free retries without end. A billed failure keeps the slot.
                if cost.is_none_or(|c| c == 0)
                    && add(&user_pk, "refunds", 1, Some(DAILY_REFUNDS))
                        .await
                        .is_ok()
                {
                    let _ = add(&user_pk, "count", -1, None).await;
                }
                Err(ApiError::Unavailable)
            }
        }
    }
}
