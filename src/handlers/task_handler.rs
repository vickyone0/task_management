use actix_web::{web, HttpResponse};
use chrono::Utc;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::{
    auth::{AdminUser, AuthUser},
    cache::CachedValue,
    errors::AppError,
    models::{Task, User},
    state::AppState,
};

#[derive(Deserialize)]
pub struct CreateTaskRequest {
    pub title: String,
    pub description: Option<String>,
    pub priority: Option<String>,
}

#[derive(Deserialize)]
pub struct AssignTasksRequest {
    pub task_ids: Vec<String>,
    pub user_id: String,
}

pub async fn create_task(
    data: web::Data<AppState>,
    admin: AdminUser,
    body: web::Json<CreateTaskRequest>,
) -> Result<HttpResponse, AppError> {
    let title = body.title.trim().to_string();
    if title.is_empty() {
        return Err(AppError::BadRequest("Title is required".to_string()));
    }

    let priority = body
        .priority
        .as_deref()
        .unwrap_or("medium")
        .to_lowercase();
    if !["high", "medium", "low"].contains(&priority.as_str()) {
        return Err(AppError::BadRequest(
            "Priority must be high, medium, or low".to_string(),
        ));
    }

    let task_id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();

    sqlx::query(
        "INSERT INTO tasks (id, title, description, status, priority, created_by_id, assigned_to_id, created_at, updated_at)
         VALUES (?, ?, ?, 'todo', ?, ?, NULL, ?, ?)",
    )
    .bind(&task_id)
    .bind(&title)
    .bind(&body.description)
    .bind(&priority)
    .bind(&admin.0.sub)
    .bind(&now)
    .bind(&now)
    .execute(&data.db)
    .await?;

    let task = sqlx::query_as::<_, Task>("SELECT * FROM tasks WHERE id = ?")
        .bind(&task_id)
        .fetch_one(&data.db)
        .await?;

    Ok(HttpResponse::Ok().json(json!({ "task": task })))
}

pub async fn assign_tasks(
    data: web::Data<AppState>,
    _admin: AdminUser,
    body: web::Json<AssignTasksRequest>,
) -> Result<HttpResponse, AppError> {
    if body.task_ids.is_empty() {
        return Err(AppError::BadRequest("task_ids cannot be empty".to_string()));
    }

    let assignee = sqlx::query_as::<_, User>("SELECT * FROM users WHERE id = ?")
        .bind(&body.user_id)
        .fetch_optional(&data.db)
        .await?
        .ok_or_else(|| AppError::NotFound("User not found".to_string()))?;

    let now = Utc::now().to_rfc3339();

    for task_id in &body.task_ids {
        let result = sqlx::query(
            "UPDATE tasks SET assigned_to_id = ?, updated_at = ? WHERE id = ?",
        )
        .bind(&body.user_id)
        .bind(&now)
        .bind(task_id)
        .execute(&data.db)
        .await?;

        if result.rows_affected() == 0 {
            return Err(AppError::NotFound(format!("Task {} not found", task_id)));
        }
    }

    // Invalidate cache for the assigned user so the next view-my-tasks is fresh.
    data.cache.remove(&body.user_id);

    let tasks = sqlx::query_as::<_, Task>(
        "SELECT * FROM tasks WHERE assigned_to_id = ? ORDER BY created_at ASC",
    )
    .bind(&body.user_id)
    .fetch_all(&data.db)
    .await?;

    Ok(HttpResponse::Ok().json(json!({
        "message": format!("{} task(s) assigned to {}", body.task_ids.len(), assignee.email),
        "assigned_to": { "id": assignee.id, "email": assignee.email },
        "tasks": tasks.iter().map(|t| json!({
            "id": t.id,
            "title": t.title,
            "status": t.status,
            "priority": t.priority,
        })).collect::<Vec<_>>()
    })))
}

pub async fn view_my_tasks(
    data: web::Data<AppState>,
    user: AuthUser,
) -> Result<HttpResponse, AppError> {
    let user_id = &user.0.sub;

    // Cache hit — return stored response with hit=true.
    if let Some(cached) = data.cache.get(user_id) {
        let mut response = cached.data.clone();
        response["cache"]["hit"] = json!(true);
        return Ok(HttpResponse::Ok().json(response));
    }

    let tasks = sqlx::query_as::<_, Task>(
        "SELECT * FROM tasks WHERE assigned_to_id = ? ORDER BY created_at ASC",
    )
    .bind(user_id)
    .fetch_all(&data.db)
    .await?;

    let task_list: Vec<serde_json::Value> = tasks
        .iter()
        .map(|t| {
            json!({
                "id": t.id,
                "title": t.title,
                "status": t.status,
                "priority": t.priority,
                "assigned_to": user.0.email,
            })
        })
        .collect();

    let response = json!({
        "user": {
            "email": user.0.email,
            "role": user.0.role,
        },
        "tasks": task_list,
        "summary": {
            "total_assigned_tasks": tasks.len(),
        },
        "cache": {
            "hit": false,
        }
    });

    // Store with hit=false; callers that read from cache will flip it to true.
    data.cache
        .insert(user_id.clone(), CachedValue { data: response.clone() });

    Ok(HttpResponse::Ok().json(response))
}
