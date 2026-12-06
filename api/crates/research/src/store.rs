//! `PAY#<country>/INFO` rows. Logic uses `expiresAt` and `lockUntil`, never DynamoDB TTL (`ttl` is cleanup only).
//!
//! Row: PK=`PAY#<CC>`, SK=`INFO`, status, data (JSON string), researchedAt, expiresAt, lockUntil (pending only), ttl.
//! Lock rule (conditional put): no row, or `expiresAt < now` and (no lockUntil or `lockUntil < now`).
//! A pending row has `expiresAt == lockUntil`, so a crashed job frees the country after 15 minutes.
//! Daily cap: item PK=`RESEARCHCAP#<yyyy-mm-dd>`, SK=`COUNT`, atomic counter with a conditional add.
use crate::{
    PaymentData, PaymentRecord, ResearchError, Status, CLEANUP_GRACE_SECS, FAILED_TTL_SECS,
    READY_TTL_SECS,
};
use aws_sdk_dynamodb::{types::AttributeValue as A, Client};
use std::collections::HashMap;
use std::sync::Mutex;

#[async_trait::async_trait]
pub trait PaymentStore: Send + Sync {
    async fn get(&self, country: &str) -> Result<Option<PaymentRecord>, ResearchError>;
    /// Conditional put of a `pending` row until `until`. `force` ignores a fresh ready/failed row (refresh),
    /// but never an unexpired lock. Returns whether this caller now holds the lock.
    async fn try_lock(
        &self,
        country: &str,
        now: i64,
        until: i64,
        force: bool,
    ) -> Result<bool, ResearchError>;
    async fn put_ready(
        &self,
        country: &str,
        data: &PaymentData,
        now: i64,
    ) -> Result<(), ResearchError>;
    /// Short expiry (1 h) so a failure does not block the country for a year.
    async fn put_failed(&self, country: &str, now: i64) -> Result<(), ResearchError>;
    /// Take one slot of today's job budget. False when `cap` is used up.
    async fn take_daily_slot(&self, day: &str, cap: u32, now: i64) -> Result<bool, ResearchError>;
}

pub fn day_of(now: i64) -> String {
    chrono::DateTime::from_timestamp(now, 0)
        .unwrap_or_default()
        .format("%Y-%m-%d")
        .to_string()
}

fn lockable(r: Option<&PaymentRecord>, now: i64, force: bool) -> bool {
    match r {
        None => true,
        Some(r) => (force || r.expires_at < now) && r.lock_until.is_none_or(|l| l < now),
    }
}

// ---------- in-memory (tests, local without DynamoDB) ----------

#[derive(Default)]
pub struct MemoryPaymentStore {
    rows: Mutex<HashMap<String, PaymentRecord>>,
    days: Mutex<HashMap<String, u32>>,
}

impl MemoryPaymentStore {
    pub fn insert(&self, r: PaymentRecord) {
        self.rows.lock().unwrap().insert(r.country.clone(), r);
    }
}

#[async_trait::async_trait]
impl PaymentStore for MemoryPaymentStore {
    async fn get(&self, country: &str) -> Result<Option<PaymentRecord>, ResearchError> {
        Ok(self.rows.lock().unwrap().get(country).cloned())
    }
    async fn try_lock(
        &self,
        country: &str,
        now: i64,
        until: i64,
        force: bool,
    ) -> Result<bool, ResearchError> {
        let mut g = self.rows.lock().unwrap();
        if !lockable(g.get(country), now, force) {
            return Ok(false);
        }
        g.insert(
            country.into(),
            PaymentRecord {
                country: country.into(),
                status: Status::Pending,
                data: None,
                researched_at: None,
                expires_at: until,
                lock_until: Some(until),
            },
        );
        Ok(true)
    }
    async fn put_ready(
        &self,
        country: &str,
        data: &PaymentData,
        now: i64,
    ) -> Result<(), ResearchError> {
        self.insert(PaymentRecord {
            country: country.into(),
            status: Status::Ready,
            data: Some(data.clone()),
            researched_at: Some(now),
            expires_at: now + READY_TTL_SECS,
            lock_until: None,
        });
        Ok(())
    }
    async fn put_failed(&self, country: &str, now: i64) -> Result<(), ResearchError> {
        self.insert(PaymentRecord {
            country: country.into(),
            status: Status::Failed,
            data: None,
            researched_at: Some(now),
            expires_at: now + FAILED_TTL_SECS,
            lock_until: None,
        });
        Ok(())
    }
    async fn take_daily_slot(&self, day: &str, cap: u32, _: i64) -> Result<bool, ResearchError> {
        let mut g = self.days.lock().unwrap();
        let n = g.entry(day.into()).or_default();
        if *n >= cap {
            return Ok(false);
        }
        *n += 1;
        Ok(true)
    }
}

// ---------- DynamoDB ----------

pub struct DynamoPaymentStore {
    client: Client,
    table: String,
}

impl DynamoPaymentStore {
    pub fn new(client: Client, table: impl Into<String>) -> Self {
        Self {
            client,
            table: table.into(),
        }
    }
}

fn err(e: impl std::fmt::Display) -> ResearchError {
    ResearchError::Store(e.to_string())
}

fn key(country: &str) -> HashMap<String, A> {
    HashMap::from([
        ("PK".into(), A::S(format!("PAY#{country}"))),
        ("SK".into(), A::S("INFO".into())),
    ])
}

pub fn to_item(r: &PaymentRecord) -> HashMap<String, A> {
    let mut m = key(&r.country);
    m.insert("status".into(), A::S(r.status.as_str().into()));
    if let Some(d) = &r.data {
        m.insert(
            "data".into(),
            A::S(serde_json::to_string(d).unwrap_or_default()),
        );
    }
    if let Some(t) = r.researched_at {
        m.insert("researchedAt".into(), A::N(t.to_string()));
    }
    m.insert("expiresAt".into(), A::N(r.expires_at.to_string()));
    if let Some(l) = r.lock_until {
        m.insert("lockUntil".into(), A::N(l.to_string()));
    }
    m.insert(
        "ttl".into(),
        A::N((r.expires_at + CLEANUP_GRACE_SECS).to_string()),
    );
    m
}

pub fn from_item(country: &str, m: &HashMap<String, A>) -> Option<PaymentRecord> {
    let n = |k: &str| {
        m.get(k)
            .and_then(|v| v.as_n().ok())
            .and_then(|s| s.parse::<i64>().ok())
    };
    Some(PaymentRecord {
        country: country.into(),
        status: Status::parse(m.get("status")?.as_s().ok()?)?,
        // An unreadable `data` makes the row look like "no data", never a panic.
        data: m
            .get("data")
            .and_then(|v| v.as_s().ok())
            .and_then(|s| serde_json::from_str(s).ok()),
        researched_at: n("researchedAt"),
        expires_at: n("expiresAt")?,
        lock_until: n("lockUntil"),
    })
}

fn is_cond_fail<E: std::error::Error + 'static, R>(
    e: &aws_sdk_dynamodb::error::SdkError<E, R>,
    f: impl Fn(&E) -> bool,
) -> bool {
    e.as_service_error().is_some_and(f)
}

#[async_trait::async_trait]
impl PaymentStore for DynamoPaymentStore {
    async fn get(&self, country: &str) -> Result<Option<PaymentRecord>, ResearchError> {
        let out = self
            .client
            .get_item()
            .table_name(&self.table)
            .set_key(Some(key(country)))
            .consistent_read(true)
            .send()
            .await
            .map_err(err)?;
        Ok(out.item().and_then(|m| from_item(country, m)))
    }

    async fn try_lock(
        &self,
        country: &str,
        now: i64,
        until: i64,
        force: bool,
    ) -> Result<bool, ResearchError> {
        let rec = PaymentRecord {
            country: country.into(),
            status: Status::Pending,
            data: None,
            researched_at: None,
            expires_at: until,
            lock_until: Some(until),
        };
        let cond = if force {
            "attribute_not_exists(PK) OR attribute_not_exists(lockUntil) OR lockUntil < :now"
        } else {
            "attribute_not_exists(PK) OR (expiresAt < :now AND (attribute_not_exists(lockUntil) OR lockUntil < :now))"
        };
        let r = self
            .client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(to_item(&rec)))
            .condition_expression(cond)
            .expression_attribute_values(":now", A::N(now.to_string()))
            .send()
            .await;
        match r {
            Ok(_) => Ok(true),
            Err(e) if is_cond_fail(&e, |s| s.is_conditional_check_failed_exception()) => Ok(false),
            Err(e) => Err(err(e)),
        }
    }

    async fn put_ready(
        &self,
        country: &str,
        data: &PaymentData,
        now: i64,
    ) -> Result<(), ResearchError> {
        let rec = PaymentRecord {
            country: country.into(),
            status: Status::Ready,
            data: Some(data.clone()),
            researched_at: Some(now),
            expires_at: now + READY_TTL_SECS,
            lock_until: None,
        };
        self.client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(to_item(&rec)))
            .send()
            .await
            .map_err(err)?;
        Ok(())
    }

    async fn put_failed(&self, country: &str, now: i64) -> Result<(), ResearchError> {
        let rec = PaymentRecord {
            country: country.into(),
            status: Status::Failed,
            data: None,
            researched_at: Some(now),
            expires_at: now + FAILED_TTL_SECS,
            lock_until: None,
        };
        self.client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(to_item(&rec)))
            .send()
            .await
            .map_err(err)?;
        Ok(())
    }

    async fn take_daily_slot(&self, day: &str, cap: u32, now: i64) -> Result<bool, ResearchError> {
        let r = self
            .client
            .update_item()
            .table_name(&self.table)
            .key("PK", A::S(format!("RESEARCHCAP#{day}")))
            .key("SK", A::S("COUNT".into()))
            .update_expression("ADD jobs :one SET #ttl = :ttl")
            .condition_expression("attribute_not_exists(jobs) OR jobs < :cap")
            .expression_attribute_names("#ttl", "ttl")
            .expression_attribute_values(":one", A::N("1".into()))
            .expression_attribute_values(":cap", A::N(cap.to_string()))
            .expression_attribute_values(":ttl", A::N((now + 3 * 24 * 3600).to_string()))
            .send()
            .await;
        match r {
            Ok(_) => Ok(true),
            Err(e) if is_cond_fail(&e, |s| s.is_conditional_check_failed_exception()) => Ok(false),
            Err(e) => Err(err(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Acceptance, CardAcceptance, Source};

    pub fn data() -> PaymentData {
        PaymentData {
            cash_usage: Some("c".into()),
            card_acceptance: CardAcceptance {
                visa: Acceptance::Common,
                mastercard: Acceptance::Rare,
                amex: Acceptance::Unknown,
                notes: None,
            },
            tips: None,
            sources: vec![Source {
                url: "https://a.example".into(),
                title: None,
            }],
        }
    }

    #[tokio::test]
    async fn only_one_caller_gets_the_lock_until_it_expires() {
        let s = MemoryPaymentStore::default();
        assert!(s.try_lock("AU", 100, 1000, false).await.unwrap());
        assert!(
            !s.try_lock("AU", 500, 1500, false).await.unwrap(),
            "pending and locked"
        );
        assert!(
            !s.try_lock("AU", 1000, 2000, true).await.unwrap(),
            "force does not break a live lock"
        );
        assert!(
            s.try_lock("AU", 1001, 2000, false).await.unwrap(),
            "expired lock can be taken"
        );
    }

    #[tokio::test]
    async fn fresh_ready_row_blocks_lock_unless_forced_or_stale() {
        let s = MemoryPaymentStore::default();
        s.put_ready("JP", &data(), 100).await.unwrap();
        assert!(!s.try_lock("JP", 200, 300, false).await.unwrap());
        assert!(s.try_lock("JP", 200, 300, true).await.unwrap());
        s.put_ready("FR", &data(), 100).await.unwrap();
        assert!(
            s.try_lock("FR", 100 + READY_TTL_SECS + 1, 9_999_999_999, false)
                .await
                .unwrap(),
            "stale by expiresAt, no TTL needed"
        );
    }

    #[tokio::test]
    async fn failed_row_expires_after_an_hour() {
        let s = MemoryPaymentStore::default();
        s.put_failed("IT", 100).await.unwrap();
        assert!(!s.try_lock("IT", 200, 300, false).await.unwrap());
        assert!(s
            .try_lock("IT", 100 + FAILED_TTL_SECS + 1, 9_999, false)
            .await
            .unwrap());
    }

    #[tokio::test]
    async fn daily_cap_counts_per_day() {
        let s = MemoryPaymentStore::default();
        assert!(s.take_daily_slot("2027-01-01", 2, 0).await.unwrap());
        assert!(s.take_daily_slot("2027-01-01", 2, 0).await.unwrap());
        assert!(!s.take_daily_slot("2027-01-01", 2, 0).await.unwrap());
        assert!(s.take_daily_slot("2027-01-02", 2, 0).await.unwrap());
    }

    #[test]
    fn dynamo_item_roundtrip_and_ttl_is_cleanup_only() {
        let r = PaymentRecord {
            country: "AU".into(),
            status: Status::Ready,
            data: Some(data()),
            researched_at: Some(5),
            expires_at: 1000,
            lock_until: None,
        };
        let item = to_item(&r);
        assert_eq!(item["PK"], A::S("PAY#AU".into()));
        assert_eq!(from_item("AU", &item), Some(r));
        assert!(item["ttl"].as_n().unwrap().parse::<i64>().unwrap() > 1000 + 86400);
        assert_eq!(day_of(0), "1970-01-01");
    }

    #[test]
    fn stale_ready_row_is_not_fresh() {
        let r = PaymentRecord {
            country: "AU".into(),
            status: Status::Ready,
            data: Some(data()),
            researched_at: Some(5),
            expires_at: 1000,
            lock_until: None,
        };
        assert!(r.is_fresh(999) && !r.is_fresh(1000));
    }
}
