use actix_web::{web, HttpResponse};
use argon2::{
    password_hash::{rand_core::OsRng, PasswordHasher, SaltString},
    Argon2,
};
use chrono::Utc;
use serde_json::json;
use uuid::Uuid;

use crate::{errors::AppError, state::AppState};

fn hash_password(password: &str) -> Result<String, AppError> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| AppError::Internal(format!("Password hashing failed: {}", e)))
}

pub async fn seed_users(data: web::Data<AppState>) -> Result<HttpResponse, AppError> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(&data.db)
        .await?;

    if count > 0 {
        return Ok(HttpResponse::Ok().json(json!({
            "message": "Users already seeded",
            "count": count
        })));
    }

    let now = Utc::now().to_rfc3339();
    let admin_id = Uuid::new_v4().to_string();
    let bond_id = Uuid::new_v4().to_string();

    sqlx::query(
        "INSERT INTO users (id, full_name, email, hashed_password, role, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&admin_id)
    .bind("Admin")
    .bind("admin@example.com")
    .bind(hash_password("Admin123!")?)
    .bind("admin")
    .bind(&now)
    .bind(&now)
    .execute(&data.db)
    .await?;

    sqlx::query(
        "INSERT INTO users (id, full_name, email, hashed_password, role, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&bond_id)
    .bind("James Bond")
    .bind("jamesbond@example.com")
    .bind(hash_password("Bond007!")?)
    .bind("staff")
    .bind(&now)
    .bind(&now)
    .execute(&data.db)
    .await?;

    Ok(HttpResponse::Ok().json(json!({
        "message": "Users seeded successfully",
        "users": [
            { "id": admin_id, "email": "admin@example.com", "role": "admin" },
            { "id": bond_id, "email": "jamesbond@example.com", "role": "staff" }
        ]
    })))
}
