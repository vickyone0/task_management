use actix_web::{web, App, HttpServer};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use std::str::FromStr;
use task_management::{cache, config, configure_app, state::AppState};

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    dotenvy::dotenv().ok();

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "task_management=info".into()),
        )
        .init();

    let cfg = config::Config::from_env();

    let connect_opts = SqliteConnectOptions::from_str(&cfg.database_url)
        .expect("Invalid DATABASE_URL")
        .create_if_missing(true);

    let db = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(connect_opts)
        .await
        .expect("Failed to connect to database");

    sqlx::migrate!("./migrations")
        .run(&db)
        .await
        .expect("Failed to run migrations");

    tracing::info!("Migrations complete");

    let state = web::Data::new(AppState {
        db,
        config: cfg,
        cache: cache::new_cache(),
    });

    let addr = "0.0.0.0:3000";
    tracing::info!("Server running on http://{}", addr);

    HttpServer::new(move || {
        App::new()
            .app_data(state.clone())
            .configure(configure_app)
    })
    .bind(addr)?
    .run()
    .await
}
