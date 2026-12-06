//! DynamoDB store. Item `PK=FX, SK=LATEST`: base, asOf, rates (map of N), fetchedAt, lockUntil.
use crate::{FxError, FxStore, Snapshot};
use aws_sdk_dynamodb::{types::AttributeValue as A, Client};
use std::collections::HashMap;

pub struct DynamoFxStore {
    client: Client,
    table: String,
}

impl DynamoFxStore {
    pub fn new(client: Client, table: impl Into<String>) -> Self {
        Self {
            client,
            table: table.into(),
        }
    }
}

fn key() -> HashMap<String, A> {
    HashMap::from([
        ("PK".into(), A::S("FX".into())),
        ("SK".into(), A::S("LATEST".into())),
    ])
}

fn err(e: impl std::fmt::Display) -> FxError {
    FxError::Store(e.to_string())
}

pub fn from_item(item: &HashMap<String, A>) -> Option<Snapshot> {
    // The lock can exist on an item that has no rates yet.
    let base = item.get("base")?.as_s().ok()?.clone();
    let as_of = item.get("asOf")?.as_s().ok()?.clone();
    let rates = item
        .get("rates")?
        .as_m()
        .ok()?
        .iter()
        .filter_map(|(k, v)| Some((k.clone(), v.as_n().ok()?.parse::<f64>().ok()?)))
        .collect();
    let fetched_at = item
        .get("fetchedAt")
        .and_then(|v| v.as_n().ok())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    Some(Snapshot {
        base,
        as_of,
        rates,
        fetched_at,
    })
}

pub fn to_item(s: &Snapshot) -> HashMap<String, A> {
    let mut item = key();
    item.insert("base".into(), A::S(s.base.clone()));
    item.insert("asOf".into(), A::S(s.as_of.clone()));
    item.insert("fetchedAt".into(), A::N(s.fetched_at.to_string()));
    item.insert(
        "rates".into(),
        A::M(
            s.rates
                .iter()
                .map(|(k, v)| (k.clone(), A::N(v.to_string())))
                .collect(),
        ),
    );
    item
}

#[async_trait::async_trait]
impl FxStore for DynamoFxStore {
    async fn get_latest(&self) -> Result<Option<Snapshot>, FxError> {
        let out = self
            .client
            .get_item()
            .table_name(&self.table)
            .set_key(Some(key()))
            .consistent_read(true)
            .send()
            .await
            .map_err(err)?;
        Ok(out.item().and_then(from_item))
    }

    async fn try_lock(&self, now: i64, until: i64) -> Result<bool, FxError> {
        let r = self
            .client
            .update_item()
            .table_name(&self.table)
            .set_key(Some(key()))
            .update_expression("SET lockUntil = :u")
            .condition_expression("attribute_not_exists(lockUntil) OR lockUntil < :now")
            .expression_attribute_values(":u", A::N(until.to_string()))
            .expression_attribute_values(":now", A::N(now.to_string()))
            .send()
            .await;
        match r {
            Ok(_) => Ok(true),
            Err(e)
                if e.as_service_error()
                    .is_some_and(|s| s.is_conditional_check_failed_exception()) =>
            {
                Ok(false)
            }
            Err(e) => Err(err(e)),
        }
    }

    async fn put_latest(&self, snap: &Snapshot) -> Result<bool, FxError> {
        let r = self
            .client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(to_item(snap)))
            .condition_expression("attribute_not_exists(asOf) OR asOf <= :a")
            .expression_attribute_values(":a", A::S(snap.as_of.clone()))
            .send()
            .await;
        match r {
            Ok(_) => Ok(true),
            Err(e)
                if e.as_service_error()
                    .is_some_and(|s| s.is_conditional_check_failed_exception()) =>
            {
                Ok(false)
            }
            Err(e) => Err(err(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn item_roundtrip() {
        let s = Snapshot {
            base: "USD".into(),
            as_of: "2027-01-01".into(),
            rates: [("EUR".into(), 0.9), ("USD".into(), 1.0)].into(),
            fetched_at: 7,
        };
        assert_eq!(from_item(&to_item(&s)), Some(s));
        assert_eq!(
            from_item(&HashMap::from([("lockUntil".into(), A::N("1".into()))])),
            None
        );
    }
}
