use actix_web::{web, HttpResponse};
use argon2::{
    password_hash::{PasswordHash, PasswordVerifier},
    Argon2,
};
use chrono::Utc;
use rand::Rng;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    auth::create_token,
    errors::AppError,
    models::{LoginChallenge, User},
    state::AppState,
};

#[derive(Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

#[derive(Deserialize)]
pub struct Verify2FARequest {
    pub login_challenge_id: String,
    pub code: String,
}

fn verify_password(password: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

fn hash_code(code: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(code.as_bytes());
    hex::encode(hasher.finalize())
}

fn generate_code() -> String {
    let n: u32 = rand::thread_rng().gen_range(0..1_000_000);
    format!("{:06}", n)
}

pub async fn login(
    data: web::Data<AppState>,
    body: web::Json<LoginRequest>,
) -> Result<HttpResponse, AppError> {
    let user = sqlx::query_as::<_, User>("SELECT * FROM users WHERE email = ?")
        .bind(&body.email)
        .fetch_optional(&data.db)
        .await?
        .ok_or_else(|| AppError::Unauthorized("Invalid email or password".to_string()))?;

    if !verify_password(&body.password, &user.hashed_password) {
        return Err(AppError::Unauthorized(
            "Invalid email or password".to_string(),
        ));
    }

    let code = generate_code();
    let code_hash = hash_code(&code);
    let challenge_id = Uuid::new_v4().to_string();
    let now = Utc::now();
    let expires_at = (now + chrono::Duration::minutes(data.config.two_fa_expiry_minutes))
        .to_rfc3339();
    let created_at = now.to_rfc3339();

    sqlx::query(
        "INSERT INTO login_challenges (id, user_id, code_hash, expires_at, used, created_at)
         VALUES (?, ?, ?, ?, 0, ?)",
    )
    .bind(&challenge_id)
    .bind(&user.id)
    .bind(&code_hash)
    .bind(&expires_at)
    .bind(&created_at)
    .execute(&data.db)
    .await?;

    let subject = "Your 2FA verification code";
    let body_text = format!(
        "Your verification code is: {}. It expires in {} minutes.",
        code, data.config.two_fa_expiry_minutes
    );

    sqlx::query(
        "INSERT INTO email_logs (id, to_email, subject, body, plain_code, sent_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(&user.email)
    .bind(subject)
    .bind(&body_text)
    .bind(&code)
    .bind(&created_at)
    .execute(&data.db)
    .await?;

    tracing::info!(
        "2FA code for {} → {} (challenge: {})",
        user.email, code, challenge_id
    );

    Ok(HttpResponse::Ok().json(json!({
        "login_challenge_id": challenge_id,
        "message": "Verification code sent. Use GET /dev/email-logs/latest to retrieve it."
    })))
}

pub async fn verify_2fa(
    data: web::Data<AppState>,
    body: web::Json<Verify2FARequest>,
) -> Result<HttpResponse, AppError> {
    let challenge =
        sqlx::query_as::<_, LoginChallenge>("SELECT * FROM login_challenges WHERE id = ?")
            .bind(&body.login_challenge_id)
            .fetch_optional(&data.db)
            .await?
            .ok_or_else(|| AppError::BadRequest("Invalid challenge ID".to_string()))?;

    if challenge.used {
        return Err(AppError::BadRequest(
            "Verification code has already been used".to_string(),
        ));
    }

    let expires_at: chrono::DateTime<chrono::Utc> =
        chrono::DateTime::parse_from_rfc3339(&challenge.expires_at)
            .map_err(|_| AppError::Internal("Invalid expiry format".to_string()))?
            .with_timezone(&chrono::Utc);

    if Utc::now() > expires_at {
        return Err(AppError::BadRequest(
            "Verification code has expired".to_string(),
        ));
    }

    if hash_code(&body.code) != challenge.code_hash {
        return Err(AppError::BadRequest(
            "Invalid verification code".to_string(),
        ));
    }

    sqlx::query("UPDATE login_challenges SET used = 1 WHERE id = ?")
        .bind(&challenge.id)
        .execute(&data.db)
        .await?;

    let user = sqlx::query_as::<_, User>("SELECT * FROM users WHERE id = ?")
        .bind(&challenge.user_id)
        .fetch_one(&data.db)
        .await?;

    let token = create_token(
        &user.id,
        &user.email,
        &user.role,
        &data.config.jwt_secret,
        data.config.jwt_expiry_hours,
    )?;

    Ok(HttpResponse::Ok().json(json!({
        "token": token,
        "token_type": "Bearer",
        "user": {
            "id": user.id,
            "email": user.email,
            "role": user.role
        }
    })))
}
