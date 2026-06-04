use actix_web::{web, HttpResponse};
use serde_json::json;

use crate::{errors::AppError, models::EmailLog, state::AppState};

pub async fn get_latest_email(data: web::Data<AppState>) -> Result<HttpResponse, AppError> {
    let log = sqlx::query_as::<_, EmailLog>(
        "SELECT * FROM email_logs ORDER BY sent_at DESC LIMIT 1",
    )
    .fetch_optional(&data.db)
    .await?
    .ok_or_else(|| AppError::NotFound("No email logs found".to_string()))?;

    Ok(HttpResponse::Ok().json(json!({
        "to": log.to_email,
        "subject": log.subject,
        "body": log.body,
        "code": log.plain_code,
        "sent_at": log.sent_at
    })))
}
