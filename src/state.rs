use sqlx::SqlitePool;

use crate::{cache::TaskCache, config::Config};

pub struct AppState {
    pub db: SqlitePool,
    pub config: Config,
    pub cache: TaskCache,
}
