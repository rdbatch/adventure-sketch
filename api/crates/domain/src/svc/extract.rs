//! Image extraction: one image in, validated form values out. Nothing about the image or the result is stored.
use super::app::*;
use crate::error::{ApiError, ApiResult};
use crate::extract::{form_schema, sanitize, ImageType, MAX_IMAGE_BYTES};
use crate::store::{Cond, Row, StoreError};
use serde_json::Value;
use std::collections::BTreeMap;

/// Extractions per user and UTC day.
pub const DAILY_EXTRACTIONS: u64 = 30;

impl App {
    /// `content_type` is the request header value. Checks run before the daily counter is touched and before
    /// the model is called: form, type, size, signature.
    pub async fn extract_form(
        &self,
        user_id: &str,
        form: &str,
        bytes: &[u8],
        content_type: Option<&str>,
    ) -> ApiResult<BTreeMap<String, String>> {
        let schema = form_schema(form).ok_or(ApiError::NotFound)?;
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
        self.count_extraction(user_id, 1).await?;
        let raw = match self.extractor.extract(&schema, bytes, kind).await {
            Ok(raw) => raw,
            Err(_) => {
                // A failed model call is not the user's extraction: give the slot back (best effort).
                let _ = self.count_extraction(user_id, -1).await;
                return Err(ApiError::Unavailable);
            }
        };
        Ok(sanitize(&schema, &raw))
    }

    /// Adds `delta` (+1 charge, -1 refund) to the count in the row `EXTRACT#<user>/<YYYY-MM-DD>` (expires with a TTL).
    /// A charge says the cap is reached when it is; a refund never goes below zero.
    async fn count_extraction(&self, user_id: &str, delta: i64) -> ApiResult<()> {
        let now = self.now();
        let pk = format!("EXTRACT#{user_id}");
        let sk = now.format("%Y-%m-%d").to_string();
        for _ in 0..5 {
            let cur = self.store.get(&pk, &sk).await?;
            let (count, version) = match &cur {
                Some(r) => (
                    r.get("count").and_then(Value::as_u64).unwrap_or(0),
                    r.get("version").and_then(Value::as_u64).unwrap_or(0),
                ),
                None => (0, 0),
            };
            if delta > 0 && count >= DAILY_EXTRACTIONS {
                return Err(ApiError::RateLimited);
            }
            if delta < 0 && count == 0 {
                return Ok(());
            }
            let mut row = Row::new();
            for (k, v) in [
                ("PK", Value::from(pk.clone())),
                ("SK", sk.clone().into()),
                ("count", count.saturating_add_signed(delta).into()),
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
