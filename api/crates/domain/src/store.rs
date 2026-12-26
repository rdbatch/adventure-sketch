//! Storage port: the few DynamoDB primitives the single-table design needs, plus an in-memory
//! implementation used by tests and by the local server when no DynamoDB endpoint is configured.
//! Rows are JSON objects that carry their own keys (`PK`, `SK`, optional `GSI1PK`/`GSI1SK`/`GSI2PK`/`GSI2SK`).
use async_trait::async_trait;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::sync::Mutex;

pub type Row = Map<String, Value>;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum StoreError {
    #[error("condition failed")]
    ConditionFailed,
    #[error("store: {0}")]
    Other(String),
}

/// Write condition. `Version(n)` means the stored row has `version == n`.
#[derive(Debug, Clone, PartialEq)]
pub enum Cond {
    None,
    NotExists,
    Exists,
    Version(u64),
    /// No row, or the number attribute `at` is below the given value (a rate-limit marker older than the cutoff).
    AtBefore(i64),
}

#[derive(Debug, Clone)]
pub enum Op {
    Put(Row, Cond),
    Delete(String, String),
}

/// One page of a GSI1 query.
pub struct Page {
    pub rows: Vec<Row>,
    pub next: Option<String>,
}

pub const MAX_TRANSACT: usize = 100;

#[async_trait]
pub trait Store: Send + Sync {
    async fn get(&self, pk: &str, sk: &str) -> Result<Option<Row>, StoreError>;
    async fn put(&self, row: Row, cond: Cond) -> Result<(), StoreError>;
    async fn delete(&self, pk: &str, sk: &str) -> Result<(), StoreError>;
    /// All rows of a partition (every page), sorted by SK, optionally filtered by SK prefix.
    async fn query(&self, pk: &str, sk_prefix: Option<&str>) -> Result<Vec<Row>, StoreError>;
    /// GSI1 (my trips): one page, `descending` by GSI1SK.
    async fn query_gsi1(
        &self,
        pk: &str,
        descending: bool,
        limit: usize,
        cursor: Option<String>,
    ) -> Result<Page, StoreError>;
    /// GSI2 (tokens and emails): every row, optionally filtered by GSI2SK prefix. Eventually consistent,
    /// and the projection may be keys only: callers re-read the base row with `get`.
    async fn query_gsi2(&self, pk: &str, sk_prefix: Option<&str>) -> Result<Vec<Row>, StoreError>;
    /// Atomic. At most `MAX_TRANSACT` operations. Any failed condition fails everything.
    async fn transact(&self, ops: Vec<Op>) -> Result<(), StoreError>;
    /// Non-atomic bulk delete, chunked by the implementation.
    async fn delete_many(&self, keys: Vec<(String, String)>) -> Result<(), StoreError>;
    /// Atomic counter: adds `delta` to the number attribute `field` of the row `pk`/`sk` (a missing row or attribute
    /// counts as 0) and sets `ttl` (epoch seconds). With `max`, the add happens only when the new value stays at or
    /// under it; otherwise `ConditionFailed` and nothing changes. Returns the new value.
    async fn add(
        &self,
        pk: &str,
        sk: &str,
        field: &str,
        delta: i64,
        max: Option<i64>,
        ttl: i64,
    ) -> Result<i64, StoreError>;
    /// Every row. Test support only (no production caller); stores that cannot scan return an error.
    async fn scan_all(&self) -> Result<Vec<Row>, StoreError> {
        Err(StoreError::Other("scan_all not supported".into()))
    }
}

pub fn s<'a>(r: &'a Row, k: &str) -> Option<&'a str> {
    r.get(k).and_then(Value::as_str)
}
pub fn pk(r: &Row) -> &str {
    s(r, "PK").unwrap_or("")
}
pub fn sk(r: &Row) -> &str {
    s(r, "SK").unwrap_or("")
}

#[derive(Default)]
pub struct MemStore {
    rows: Mutex<BTreeMap<(String, String), Row>>,
}

impl MemStore {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn len(&self) -> usize {
        self.rows.lock().unwrap().len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Every row (test helper).
    pub fn dump(&self) -> Vec<Row> {
        self.rows.lock().unwrap().values().cloned().collect()
    }
}

type Map2 = BTreeMap<(String, String), Row>;

fn check(map: &Map2, row: &Row, cond: &Cond) -> Result<(), StoreError> {
    let cur = map.get(&(pk(row).to_string(), sk(row).to_string()));
    let ok = match cond {
        Cond::None => true,
        Cond::NotExists => cur.is_none(),
        Cond::Exists => cur.is_some(),
        Cond::Version(n) => cur.and_then(|c| c.get("version")).and_then(Value::as_u64) == Some(*n),
        Cond::AtBefore(cut) => {
            cur.is_none_or(|c| c.get("at").and_then(Value::as_i64).is_none_or(|a| a < *cut))
        }
    };
    if ok {
        Ok(())
    } else {
        Err(StoreError::ConditionFailed)
    }
}

#[async_trait]
impl Store for MemStore {
    async fn add(
        &self,
        p: &str,
        s_: &str,
        field: &str,
        delta: i64,
        max: Option<i64>,
        ttl: i64,
    ) -> Result<i64, StoreError> {
        let mut m = self.rows.lock().unwrap();
        let k = (p.to_string(), s_.to_string());
        let cur = m
            .get(&k)
            .and_then(|r| r.get(field))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let new = cur.saturating_add(delta);
        if max.is_some_and(|x| new > x) {
            return Err(StoreError::ConditionFailed);
        }
        let row = m.entry(k).or_insert_with(|| {
            let mut r = Row::new();
            r.insert("PK".into(), p.into());
            r.insert("SK".into(), s_.into());
            r
        });
        row.insert(field.into(), new.into());
        row.insert("ttl".into(), ttl.into());
        Ok(new)
    }
    async fn scan_all(&self) -> Result<Vec<Row>, StoreError> {
        Ok(self.dump())
    }
    async fn get(&self, pk: &str, sk: &str) -> Result<Option<Row>, StoreError> {
        Ok(self
            .rows
            .lock()
            .unwrap()
            .get(&(pk.to_string(), sk.to_string()))
            .cloned())
    }
    async fn put(&self, row: Row, cond: Cond) -> Result<(), StoreError> {
        let mut m = self.rows.lock().unwrap();
        check(&m, &row, &cond)?;
        m.insert((pk(&row).to_string(), sk(&row).to_string()), row);
        Ok(())
    }
    async fn delete(&self, pk: &str, sk: &str) -> Result<(), StoreError> {
        self.rows
            .lock()
            .unwrap()
            .remove(&(pk.to_string(), sk.to_string()));
        Ok(())
    }
    async fn query(&self, p: &str, prefix: Option<&str>) -> Result<Vec<Row>, StoreError> {
        let m = self.rows.lock().unwrap();
        Ok(m.iter()
            .filter(|((a, b), _)| a == p && prefix.is_none_or(|x| b.starts_with(x)))
            .map(|(_, r)| r.clone())
            .collect())
    }
    async fn query_gsi1(
        &self,
        p: &str,
        descending: bool,
        limit: usize,
        cursor: Option<String>,
    ) -> Result<Page, StoreError> {
        let m = self.rows.lock().unwrap();
        let mut v: Vec<&Row> = m.values().filter(|r| s(r, "GSI1PK") == Some(p)).collect();
        v.sort_by(|a, b| s(a, "GSI1SK").cmp(&s(b, "GSI1SK")).then(sk(a).cmp(sk(b))));
        if descending {
            v.reverse();
        }
        // cursor = "<GSI1SK>|<PK>"
        let key = |r: &Row| format!("{}|{}", s(r, "GSI1SK").unwrap_or(""), pk(r));
        let v: Vec<&Row> = match &cursor {
            Some(c) => v.into_iter().skip_while(|r| key(r) != *c).skip(1).collect(),
            None => v,
        };
        let more = v.len() > limit;
        let rows: Vec<Row> = v.into_iter().take(limit).cloned().collect();
        let next = if more { rows.last().map(key) } else { None };
        Ok(Page { rows, next })
    }
    async fn query_gsi2(&self, p: &str, prefix: Option<&str>) -> Result<Vec<Row>, StoreError> {
        let m = self.rows.lock().unwrap();
        let mut v: Vec<Row> = m
            .values()
            .filter(|r| {
                s(r, "GSI2PK") == Some(p)
                    && prefix.is_none_or(|x| s(r, "GSI2SK").unwrap_or("").starts_with(x))
            })
            .cloned()
            .collect();
        v.sort_by(|a, b| s(a, "GSI2SK").cmp(&s(b, "GSI2SK")));
        Ok(v)
    }
    async fn transact(&self, ops: Vec<Op>) -> Result<(), StoreError> {
        if ops.len() > MAX_TRANSACT {
            return Err(StoreError::Other("transaction too large".into()));
        }
        let mut m = self.rows.lock().unwrap();
        for op in &ops {
            if let Op::Put(r, c) = op {
                check(&m, r, c)?;
            }
        }
        for op in ops {
            match op {
                Op::Put(r, _) => {
                    m.insert((pk(&r).to_string(), sk(&r).to_string()), r);
                }
                Op::Delete(a, b) => {
                    m.remove(&(a, b));
                }
            }
        }
        Ok(())
    }
    async fn delete_many(&self, keys: Vec<(String, String)>) -> Result<(), StoreError> {
        let mut m = self.rows.lock().unwrap();
        for k in keys {
            m.remove(&k);
        }
        Ok(())
    }
}
