//! In-memory store with the same lock semantics as DynamoDB. For tests and quick local runs.
use crate::{FxError, FxStore, Snapshot};
use std::sync::Mutex;

#[derive(Default)]
pub struct MemoryFxStore {
    inner: Mutex<(Option<Snapshot>, Option<i64>)>,
}

impl MemoryFxStore {
    pub fn with(snap: Snapshot) -> Self {
        Self {
            inner: Mutex::new((Some(snap), None)),
        }
    }
}

#[async_trait::async_trait]
impl FxStore for MemoryFxStore {
    async fn get_latest(&self) -> Result<Option<Snapshot>, FxError> {
        Ok(self.inner.lock().unwrap().0.clone())
    }
    async fn try_lock(&self, now: i64, until: i64) -> Result<bool, FxError> {
        let mut g = self.inner.lock().unwrap();
        if g.1.is_none_or(|l| l < now) {
            g.1 = Some(until);
            Ok(true)
        } else {
            Ok(false)
        }
    }
    async fn put_latest(&self, snap: &Snapshot) -> Result<bool, FxError> {
        let mut g = self.inner.lock().unwrap();
        if let Some(cur) = &g.0 {
            if cur.as_of > snap.as_of {
                return Ok(false);
            }
        }
        g.0 = Some(snap.clone());
        g.1 = None;
        Ok(true)
    }
}
