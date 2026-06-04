use dashmap::DashMap;
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone)]
pub struct CachedValue {
    pub data: Value,
}

pub type TaskCache = Arc<DashMap<String, CachedValue>>;

pub fn new_cache() -> TaskCache {
    Arc::new(DashMap::new())
}
