//! DynamoDB implementation of the `Store` port (single table `PK`/`SK`, GSI1B for my trips, GSI2).
use adventure_sketch_domain::store::{Cond, Op, Page, Row, Store, StoreError, MAX_TRANSACT};
use async_trait::async_trait;
use aws_sdk_dynamodb::{
    error::SdkError,
    types::{
        AttributeDefinition, AttributeValue, BillingMode, Delete, DeleteRequest,
        GlobalSecondaryIndex, KeySchemaElement, KeyType, Projection, ProjectionType, Put,
        ScalarAttributeType, TransactWriteItem, WriteRequest,
    },
    Client,
};
use base64::Engine;
use serde_json::{Map, Number, Value};
use std::collections::HashMap;

type Item = HashMap<String, AttributeValue>;

/// The "my trips" index. It has its own name because DynamoDB cannot change a GSI's projection in place: the old
/// `GSI1` index was replaced when `coverColors` joined its projection. Its keys are still `GSI1PK` and `GSI1SK`.
const MY_TRIPS_INDEX: &str = "GSI1B";

pub struct DynamoStore {
    client: Client,
    table: String,
}

fn other<E: std::fmt::Display>(e: E) -> StoreError {
    StoreError::Other(e.to_string())
}

/// An AWS SDK error, with its full cause chain in the message. Counts DynamoDB throttles.
fn sdk<E: std::error::Error>(e: E) -> StoreError {
    let m = aws_sdk_dynamodb::error::DisplayErrorContext(&e).to_string();
    if m.contains("Throttl")
        || m.contains("ProvisionedThroughputExceeded")
        || m.contains("RequestLimitExceeded")
    {
        adventure_sketch_metrics::Emf::new()
            .group(&[&[]])
            .metric(
                "DynamoThrottles",
                1.0,
                adventure_sketch_metrics::Unit::Count,
            )
            .emit();
    }
    StoreError::Other(m)
}

/// JSON to attribute value.
pub fn to_av(v: &Value) -> AttributeValue {
    match v {
        Value::Null => AttributeValue::Null(true),
        Value::Bool(b) => AttributeValue::Bool(*b),
        Value::Number(n) => AttributeValue::N(n.to_string()),
        Value::String(s) => AttributeValue::S(s.clone()),
        Value::Array(a) => AttributeValue::L(a.iter().map(to_av).collect()),
        Value::Object(m) => {
            AttributeValue::M(m.iter().map(|(k, v)| (k.clone(), to_av(v))).collect())
        }
    }
}

/// Attribute value to JSON.
pub fn from_av(a: &AttributeValue) -> Value {
    match a {
        AttributeValue::S(s) => Value::String(s.clone()),
        AttributeValue::N(n) => n
            .parse::<i64>()
            .map(Number::from)
            .or_else(|_| n.parse::<u64>().map(Number::from))
            .ok()
            .or_else(|| n.parse::<f64>().ok().and_then(Number::from_f64))
            .map(Value::Number)
            .unwrap_or(Value::Null),
        AttributeValue::Bool(b) => Value::Bool(*b),
        AttributeValue::Null(_) => Value::Null,
        AttributeValue::L(l) => Value::Array(l.iter().map(from_av).collect()),
        AttributeValue::M(m) => {
            Value::Object(m.iter().map(|(k, v)| (k.clone(), from_av(v))).collect())
        }
        AttributeValue::Ss(s) => Value::Array(s.iter().cloned().map(Value::String).collect()),
        _ => Value::Null,
    }
}

fn item_of(r: &Row) -> Item {
    r.iter().map(|(k, v)| (k.clone(), to_av(v))).collect()
}

fn row_of(i: &Item) -> Row {
    i.iter()
        .map(|(k, v)| (k.clone(), from_av(v)))
        .collect::<Map<_, _>>()
}

fn key(pk: &str, sk: &str) -> Item {
    HashMap::from([
        ("PK".to_string(), AttributeValue::S(pk.into())),
        ("SK".to_string(), AttributeValue::S(sk.into())),
    ])
}

fn s_of<'a>(r: &'a Row, k: &str) -> &'a str {
    r.get(k).and_then(Value::as_str).unwrap_or("")
}

/// (expression, value of `:v` and the attribute name behind `#v`)
type CondValue = Option<(&'static str, i64)>;
fn cond_expr(c: &Cond) -> Option<(&'static str, CondValue)> {
    match c {
        Cond::None => None,
        Cond::NotExists => Some(("attribute_not_exists(PK)", None)),
        Cond::Exists => Some(("attribute_exists(PK)", None)),
        Cond::Version(n) => Some(("#v = :v", Some(("version", *n as i64)))),
        Cond::AtBefore(cut) => Some((
            "attribute_not_exists(PK) OR attribute_not_exists(#v) OR #v < :v",
            Some(("at", *cut)),
        )),
    }
}

impl DynamoStore {
    pub fn new(client: Client, table: impl Into<String>) -> Self {
        Self {
            client,
            table: table.into(),
        }
    }

    pub fn client(&self) -> &Client {
        &self.client
    }

    /// Client from the default AWS config. `endpoint` points at DynamoDB Local.
    pub async fn connect(table: &str, endpoint: Option<&str>) -> Self {
        let mut cfg = aws_config::defaults(aws_config::BehaviorVersion::latest());
        if let Some(e) = endpoint {
            cfg = cfg.endpoint_url(e);
        }
        Self::new(Client::new(&cfg.load().await), table)
    }

    /// Creates the table with both GSIs when it does not exist (local development only).
    pub async fn ensure_table(&self) -> Result<(), StoreError> {
        let names = self.client.list_tables().send().await.map_err(sdk)?;
        if names.table_names().iter().any(|n| n == &self.table) {
            return Ok(());
        }
        let attr = |n: &str| {
            AttributeDefinition::builder()
                .attribute_name(n)
                .attribute_type(ScalarAttributeType::S)
                .build()
                .map_err(sdk)
        };
        let ks = |n: &str, t: KeyType| {
            KeySchemaElement::builder()
                .attribute_name(n)
                .key_type(t)
                .build()
                .map_err(sdk)
        };
        // Same projections as infra/lib/adventure-sketch-stack.ts (keep in sync).
        // `key` names the key attributes (`{key}PK`, `{key}SK`); `index` is the index name, which can differ.
        let gsi = |index: &str,
                   key: &str,
                   attrs: &[&str]|
         -> Result<GlobalSecondaryIndex, StoreError> {
            GlobalSecondaryIndex::builder()
                .index_name(index)
                .key_schema(ks(&format!("{key}PK"), KeyType::Hash)?)
                .key_schema(ks(&format!("{key}SK"), KeyType::Range)?)
                .projection(
                    Projection::builder()
                        .projection_type(ProjectionType::Include)
                        .set_non_key_attributes(Some(attrs.iter().map(|a| a.to_string()).collect()))
                        .build(),
                )
                .build()
                .map_err(sdk)
        };
        self.client
            .create_table()
            .table_name(&self.table)
            .billing_mode(BillingMode::PayPerRequest)
            .attribute_definitions(attr("PK")?)
            .attribute_definitions(attr("SK")?)
            .attribute_definitions(attr("GSI1PK")?)
            .attribute_definitions(attr("GSI1SK")?)
            .attribute_definitions(attr("GSI2PK")?)
            .attribute_definitions(attr("GSI2SK")?)
            .key_schema(ks("PK", KeyType::Hash)?)
            .key_schema(ks("SK", KeyType::Range)?)
            .global_secondary_indexes(gsi(
                MY_TRIPS_INDEX,
                "GSI1",
                &[
                    "tripId",
                    "role",
                    "tripName",
                    "startDate",
                    "endDate",
                    "cities",
                    "coverColors",
                    "private",
                ],
            )?)
            .global_secondary_indexes(gsi(
                "GSI2",
                "GSI2",
                &[
                    "email",
                    "role",
                    "userId",
                    "status",
                    "tokenHash",
                    "expiresAt",
                    "usedAt",
                    "tripId",
                ],
            )?)
            .send()
            .await
            .map_err(sdk)?;
        Ok(())
    }

    fn put_op(&self, row: &Row, cond: &Cond) -> Result<Put, StoreError> {
        let mut p = Put::builder()
            .table_name(&self.table)
            .set_item(Some(item_of(row)));
        if let Some((expr, v)) = cond_expr(cond) {
            p = p.condition_expression(expr);
            if let Some((attr, n)) = v {
                p = p
                    .expression_attribute_names("#v", attr)
                    .expression_attribute_values(":v", AttributeValue::N(n.to_string()));
            }
        }
        p.build().map_err(sdk)
    }

    async fn query_all(
        &self,
        index: Option<&str>,
        pk_attr: &str,
        sk_attr: &str,
        pk: &str,
        prefix: Option<&str>,
    ) -> Result<Vec<Row>, StoreError> {
        let mut out = vec![];
        let mut start: Option<Item> = None;
        loop {
            let mut q = self
                .client
                .query()
                .table_name(&self.table)
                .set_exclusive_start_key(start.take())
                .expression_attribute_names("#p", pk_attr)
                .expression_attribute_values(":p", AttributeValue::S(pk.into()));
            q = match prefix {
                Some(x) => q
                    .key_condition_expression("#p = :p AND begins_with(#s, :x)")
                    .expression_attribute_names("#s", sk_attr)
                    .expression_attribute_values(":x", AttributeValue::S(x.into())),
                None => q.key_condition_expression("#p = :p"),
            };
            q = match index {
                Some(i) => q.index_name(i),
                None => q.consistent_read(true),
            };
            let page = q.send().await.map_err(sdk)?;
            out.extend(page.items().iter().map(row_of));
            match page.last_evaluated_key() {
                Some(k) if !k.is_empty() => start = Some(k.clone()),
                _ => return Ok(out),
            }
        }
    }
}

#[async_trait]
impl Store for DynamoStore {
    async fn add(
        &self,
        pk: &str,
        sk: &str,
        field: &str,
        delta: i64,
        max: Option<i64>,
        ttl: i64,
    ) -> Result<i64, StoreError> {
        let mut req = self
            .client
            .update_item()
            .table_name(&self.table)
            .set_key(Some(key(pk, sk)))
            .update_expression("ADD #f :d SET #t = :ttl")
            .expression_attribute_names("#f", field)
            .expression_attribute_names("#t", "ttl")
            .expression_attribute_values(":d", AttributeValue::N(delta.to_string()))
            .expression_attribute_values(":ttl", AttributeValue::N(ttl.to_string()))
            .return_values(aws_sdk_dynamodb::types::ReturnValue::UpdatedNew);
        if let Some(x) = max {
            // DynamoDB cannot add inside a condition: compare the old value with `max - delta` instead.
            if delta > x {
                return Err(StoreError::ConditionFailed);
            }
            req = req
                .condition_expression("attribute_not_exists(#f) OR #f <= :lim")
                .expression_attribute_values(":lim", AttributeValue::N((x - delta).to_string()));
        }
        match req.send().await {
            Ok(out) => Ok(out
                .attributes()
                .and_then(|a| a.get(field))
                .and_then(|v| v.as_n().ok())
                .and_then(|n| n.parse().ok())
                .unwrap_or(0)),
            Err(SdkError::ServiceError(e)) if e.err().is_conditional_check_failed_exception() => {
                Err(StoreError::ConditionFailed)
            }
            Err(e) => Err(other(e)),
        }
    }

    async fn get(&self, pk: &str, sk: &str) -> Result<Option<Row>, StoreError> {
        let out = self
            .client
            .get_item()
            .table_name(&self.table)
            .set_key(Some(key(pk, sk)))
            .consistent_read(true)
            .send()
            .await
            .map_err(sdk)?;
        Ok(out.item().map(row_of))
    }

    async fn put(&self, row: Row, cond: Cond) -> Result<(), StoreError> {
        let mut req = self
            .client
            .put_item()
            .table_name(&self.table)
            .set_item(Some(item_of(&row)));
        if let Some((expr, v)) = cond_expr(&cond) {
            req = req.condition_expression(expr);
            if let Some((attr, n)) = v {
                req = req
                    .expression_attribute_names("#v", attr)
                    .expression_attribute_values(":v", AttributeValue::N(n.to_string()));
            }
        }
        match req.send().await {
            Ok(_) => Ok(()),
            Err(SdkError::ServiceError(e)) if e.err().is_conditional_check_failed_exception() => {
                Err(StoreError::ConditionFailed)
            }
            Err(e) => Err(other(e)),
        }
    }

    async fn delete(&self, pk: &str, sk: &str) -> Result<(), StoreError> {
        self.client
            .delete_item()
            .table_name(&self.table)
            .set_key(Some(key(pk, sk)))
            .send()
            .await
            .map_err(sdk)?;
        Ok(())
    }

    async fn query(&self, pk: &str, prefix: Option<&str>) -> Result<Vec<Row>, StoreError> {
        self.query_all(None, "PK", "SK", pk, prefix).await
    }

    async fn query_gsi1(
        &self,
        pk: &str,
        descending: bool,
        limit: usize,
        cursor: Option<String>,
    ) -> Result<Page, StoreError> {
        let start = match cursor {
            Some(c) => {
                let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
                    .decode(c)
                    .map_err(|_| other("invalid cursor"))?;
                let m: HashMap<String, String> =
                    serde_json::from_slice(&raw).map_err(|_| other("invalid cursor"))?;
                let allowed = ["PK", "SK", "GSI1PK", "GSI1SK"];
                if m.keys().any(|k| !allowed.contains(&k.as_str())) {
                    return Err(other("invalid cursor"));
                }
                Some(
                    m.into_iter()
                        .map(|(k, v)| (k, AttributeValue::S(v)))
                        .collect::<Item>(),
                )
            }
            None => None,
        };
        let out = self
            .client
            .query()
            .table_name(&self.table)
            .index_name(MY_TRIPS_INDEX)
            .key_condition_expression("GSI1PK = :p")
            .expression_attribute_values(":p", AttributeValue::S(pk.into()))
            .scan_index_forward(!descending)
            .limit(limit as i32)
            .set_exclusive_start_key(start)
            .send()
            .await
            .map_err(sdk)?;
        let next = out.last_evaluated_key().filter(|k| !k.is_empty()).map(|k| {
            let m: HashMap<&String, String> = k
                .iter()
                .filter_map(|(a, v)| v.as_s().ok().map(|s| (a, s.clone())))
                .collect();
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(serde_json::to_vec(&m).unwrap_or_default())
        });
        Ok(Page {
            rows: out.items().iter().map(row_of).collect(),
            next,
        })
    }

    async fn query_gsi2(&self, pk: &str, prefix: Option<&str>) -> Result<Vec<Row>, StoreError> {
        let mut rows = self
            .query_all(Some("GSI2"), "GSI2PK", "GSI2SK", pk, prefix)
            .await?;
        // callers re-read base rows; make sure the keys are there even for a keys-only projection
        rows.retain(|r| !s_of(r, "PK").is_empty() && !s_of(r, "SK").is_empty());
        Ok(rows)
    }

    async fn transact(&self, ops: Vec<Op>) -> Result<(), StoreError> {
        if ops.len() > MAX_TRANSACT {
            return Err(other("transaction too large"));
        }
        let mut items = vec![];
        for op in &ops {
            items.push(match op {
                Op::Put(r, c) => TransactWriteItem::builder().put(self.put_op(r, c)?).build(),
                Op::Delete(pk, sk) => TransactWriteItem::builder()
                    .delete(
                        Delete::builder()
                            .table_name(&self.table)
                            .set_key(Some(key(pk, sk)))
                            .build()
                            .map_err(sdk)?,
                    )
                    .build(),
            });
        }
        match self
            .client
            .transact_write_items()
            .set_transact_items(Some(items))
            .send()
            .await
        {
            Ok(_) => Ok(()),
            Err(SdkError::ServiceError(e)) if e.err().is_transaction_canceled_exception() => {
                Err(StoreError::ConditionFailed)
            }
            Err(e) => Err(other(e)),
        }
    }

    async fn delete_many(&self, keys: Vec<(String, String)>) -> Result<(), StoreError> {
        for chunk in keys.chunks(25) {
            let mut reqs: Vec<WriteRequest> = chunk
                .iter()
                .map(|(p, s)| {
                    Ok(WriteRequest::builder()
                        .delete_request(
                            DeleteRequest::builder()
                                .set_key(Some(key(p, s)))
                                .build()
                                .map_err(sdk)?,
                        )
                        .build())
                })
                .collect::<Result<_, StoreError>>()?;
            for attempt in 0..6u64 {
                let out = self
                    .client
                    .batch_write_item()
                    .request_items(&self.table, reqs)
                    .send()
                    .await
                    .map_err(sdk)?;
                reqs = out
                    .unprocessed_items()
                    .and_then(|m| m.get(&self.table).cloned())
                    .unwrap_or_default();
                if reqs.is_empty() {
                    break;
                }
                if attempt == 5 {
                    return Err(other("batch delete left unprocessed items"));
                }
                tokio::time::sleep(std::time::Duration::from_millis(50 << attempt)).await;
            }
        }
        Ok(())
    }
}

/// Test support: a store on its own, lazily created table of a DynamoDB Local (`DYNAMODB_ENDPOINT`).
/// Each instance gets a fresh table, so tests do not see each other's rows. The table is created on the
/// first call, inside the caller's runtime (the SDK client must not outlive the runtime that built it).
pub struct TempTableStore {
    endpoint: String,
    table: String,
    inner: tokio::sync::OnceCell<DynamoStore>,
}

impl TempTableStore {
    /// `Some` when `DYNAMODB_ENDPOINT` is set (opt-in integration mode).
    pub fn from_env() -> Option<Self> {
        let endpoint = std::env::var("DYNAMODB_ENDPOINT")
            .ok()
            .filter(|e| !e.is_empty())?;
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        Some(Self {
            endpoint,
            table: format!("t{}_{t}_{n}", std::process::id()),
            inner: tokio::sync::OnceCell::new(),
        })
    }

    pub fn table_name(&self) -> &str {
        &self.table
    }

    pub async fn store(&self) -> &DynamoStore {
        self.inner
            .get_or_init(|| async {
                // DynamoDB Local accepts any credentials and region
                std::env::set_var("AWS_ACCESS_KEY_ID", "local");
                std::env::set_var("AWS_SECRET_ACCESS_KEY", "local");
                if std::env::var("AWS_REGION").is_err() {
                    std::env::set_var("AWS_REGION", "us-east-2");
                }
                let s = DynamoStore::connect(&self.table, Some(&self.endpoint)).await;
                s.ensure_table().await.expect("create table");
                s
            })
            .await
    }
}

#[async_trait]
impl Store for TempTableStore {
    async fn add(
        &self,
        pk: &str,
        sk: &str,
        field: &str,
        delta: i64,
        max: Option<i64>,
        ttl: i64,
    ) -> Result<i64, StoreError> {
        self.store().await.add(pk, sk, field, delta, max, ttl).await
    }
    async fn get(&self, pk: &str, sk: &str) -> Result<Option<Row>, StoreError> {
        self.store().await.get(pk, sk).await
    }
    async fn put(&self, row: Row, cond: Cond) -> Result<(), StoreError> {
        self.store().await.put(row, cond).await
    }
    async fn delete(&self, pk: &str, sk: &str) -> Result<(), StoreError> {
        self.store().await.delete(pk, sk).await
    }
    async fn query(&self, pk: &str, prefix: Option<&str>) -> Result<Vec<Row>, StoreError> {
        self.store().await.query(pk, prefix).await
    }
    async fn query_gsi1(
        &self,
        pk: &str,
        descending: bool,
        limit: usize,
        cursor: Option<String>,
    ) -> Result<Page, StoreError> {
        self.store()
            .await
            .query_gsi1(pk, descending, limit, cursor)
            .await
    }
    async fn query_gsi2(&self, pk: &str, prefix: Option<&str>) -> Result<Vec<Row>, StoreError> {
        self.store().await.query_gsi2(pk, prefix).await
    }
    async fn transact(&self, ops: Vec<Op>) -> Result<(), StoreError> {
        self.store().await.transact(ops).await
    }
    async fn delete_many(&self, keys: Vec<(String, String)>) -> Result<(), StoreError> {
        self.store().await.delete_many(keys).await
    }
    async fn scan_all(&self) -> Result<Vec<Row>, StoreError> {
        let s = self.store().await;
        let mut out = vec![];
        let mut start: Option<Item> = None;
        loop {
            let page = s
                .client
                .scan()
                .table_name(&s.table)
                .consistent_read(true)
                .set_exclusive_start_key(start.take())
                .send()
                .await
                .map_err(sdk)?;
            out.extend(page.items().iter().map(row_of));
            match page.last_evaluated_key() {
                Some(k) if !k.is_empty() => start = Some(k.clone()),
                _ => return Ok(out),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn json_round_trips_through_attribute_values() {
        let v =
            json!({"a": "x", "n": 3, "f": 1.5, "b": true, "l": [1, "two", null], "m": {"k": "v"}});
        assert_eq!(from_av(&to_av(&v)), v);
    }
}
