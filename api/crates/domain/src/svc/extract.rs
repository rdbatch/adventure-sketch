//! Image extraction: one image in, validated form values out. Nothing about the image or the result is stored.
use super::app::*;
use crate::error::{ApiError, ApiResult};
use crate::extract::{form_schema, sanitize, ImageType, MAX_IMAGE_BYTES};
use crate::store::{Cond, Row, StoreError};
use crate::validate;
use serde_json::Value;
use std::collections::BTreeMap;

/// Extractions per user and UTC day.
pub const DAILY_EXTRACTIONS: u64 = 30;
/// Model spend for all users together per UTC day, in millionths of a US dollar ($10). At the cap the API answers 503
/// until the next UTC day.
pub const DAILY_BUDGET_MICROS: u64 = 10_000_000;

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
            .ok_or_else(|| {
                ApiError::bad("Content-Type must be image/png, image/jpeg or image/webp")
            })?;
        if bytes.is_empty() {
            return Err(ApiError::bad("image is empty"));
        }
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err(ApiError::PayloadTooLarge);
        }
        if !kind.matches(bytes) {
            return Err(ApiError::bad("image does not match its Content-Type"));
        }
        if self.spent_today().await? >= DAILY_BUDGET_MICROS {
            return Err(ApiError::Unavailable);
        }
        self.count_extraction(user_id, 1).await?;
        let raw = match self.extractor.extract(&schema, bytes, kind).await {
            Ok(done) => {
                // Best effort: the answer is worth returning even if the spend row cannot be written.
                let _ = self.add_spend(done.cost_micros).await;
                done.value
            }
            Err(_) => {
                // A failed model call is not the user's extraction: give the slot back (best effort).
                let _ = self.count_extraction(user_id, -1).await;
                return Err(ApiError::Unavailable);
            }
        };
        Ok(sanitize(&schema, &raw, near))
    }

    /// Adds `delta` (+1 charge, -1 refund) to the count in the row `EXTRACT#<user>/<YYYY-MM-DD>` (expires with a TTL).
    /// A charge says the cap is reached when it is; a refund never goes below zero.
    async fn count_extraction(&self, user_id: &str, delta: i64) -> ApiResult<()> {
        let pk = format!("EXTRACT#{user_id}");
        let cap = (delta > 0).then_some(DAILY_EXTRACTIONS);
        self.add_to_day_row(&pk, "count", delta, cap).await
    }

    /// Model spend so far today, all users.
    async fn spent_today(&self) -> ApiResult<u64> {
        let sk = self.now().format("%Y-%m-%d").to_string();
        Ok(self
            .store
            .get(SPEND_PK, &sk)
            .await?
            .and_then(|r| r.get("micros").and_then(Value::as_u64))
            .unwrap_or(0))
    }

    async fn add_spend(&self, micros: u64) -> ApiResult<()> {
        if micros == 0 {
            return Ok(());
        }
        let delta = i64::try_from(micros).unwrap_or(i64::MAX);
        self.add_to_day_row(SPEND_PK, "micros", delta, None).await
    }

    /// Adds `delta` to `field` in the row `<pk>/<YYYY-MM-DD>` with a version check (expires with a TTL). With a
    /// `cap`, a charge at or over it fails with `RateLimited`; the value never goes below zero.
    async fn add_to_day_row(
        &self,
        pk: &str,
        field: &str,
        delta: i64,
        cap: Option<u64>,
    ) -> ApiResult<()> {
        let now = self.now();
        let sk = now.format("%Y-%m-%d").to_string();
        for _ in 0..5 {
            let cur = self.store.get(pk, &sk).await?;
            let (count, version) = match &cur {
                Some(r) => (
                    r.get(field).and_then(Value::as_u64).unwrap_or(0),
                    r.get("version").and_then(Value::as_u64).unwrap_or(0),
                ),
                None => (0, 0),
            };
            if delta > 0 && cap.is_some_and(|c| count >= c) {
                return Err(ApiError::RateLimited);
            }
            if delta < 0 && count == 0 {
                return Ok(());
            }
            let mut row = Row::new();
            for (k, v) in [
                ("PK", Value::from(pk)),
                ("SK", sk.clone().into()),
                (field, count.saturating_add_signed(delta).into()),
                ("version", (version + 1).into()),
                ("ttl", (now.timestamp() + 2 * 86_400).into()),
            ] {
                row.insert(k.to_string(), v);
            }
            let cond = if cur.is_some() {
                Cond::Version(version)
            } else {
                Cond::NotExists
            };
            match self.store.put(row, cond).await {
                Ok(()) => return Ok(()),
                Err(StoreError::ConditionFailed) => continue,
                Err(e) => return Err(e.into()),
            }
        }
        Err(ApiError::RateLimited)
    }
}
