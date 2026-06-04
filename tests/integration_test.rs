use actix_web::{http::StatusCode, test, web, App};
use serde_json::{json, Value};
use sqlx::SqlitePool;

use task_management::{cache::new_cache, config::Config, configure_app, state::AppState};

async fn make_state() -> web::Data<AppState> {
    let db = SqlitePool::connect("sqlite::memory:")
        .await
        .expect("Failed to create in-memory SQLite");
    sqlx::migrate!("./migrations")
        .run(&db)
        .await
        .expect("Failed to run migrations");
    web::Data::new(AppState {
        db,
        config: Config {
            database_url: "sqlite::memory:".into(),
            jwt_secret: "test-jwt-secret-key".into(),
            jwt_expiry_hours: 24,
            two_fa_expiry_minutes: 5,
        },
        cache: new_cache(),
    })
}

// Each helper re-uses the shared state (Arc-backed DB pool and cache) but
// creates a fresh actix service, which avoids naming the opaque Service type.

async fn post(state: &web::Data<AppState>, uri: &str, body: Value) -> (StatusCode, Value) {
    let app = test::init_service(
        App::new()
            .app_data(state.clone())
            .configure(configure_app),
    )
    .await;
    let req = test::TestRequest::post()
        .uri(uri)
        .set_json(&body)
        .to_request();
    let resp = test::call_service(&app, req).await;
    let status = resp.status();
    let json: Value = test::read_body_json(resp).await;
    (status, json)
}

async fn post_auth(
    state: &web::Data<AppState>,
    uri: &str,
    body: Value,
    token: &str,
) -> (StatusCode, Value) {
    let app = test::init_service(
        App::new()
            .app_data(state.clone())
            .configure(configure_app),
    )
    .await;
    let req = test::TestRequest::post()
        .uri(uri)
        .insert_header(("Authorization", format!("Bearer {}", token)))
        .set_json(&body)
        .to_request();
    let resp = test::call_service(&app, req).await;
    let status = resp.status();
    let json: Value = test::read_body_json(resp).await;
    (status, json)
}

async fn get(state: &web::Data<AppState>, uri: &str, token: Option<&str>) -> (StatusCode, Value) {
    let app = test::init_service(
        App::new()
            .app_data(state.clone())
            .configure(configure_app),
    )
    .await;
    let mut builder = test::TestRequest::get().uri(uri);
    if let Some(t) = token {
        builder = builder.insert_header(("Authorization", format!("Bearer {}", t)));
    }
    let resp = test::call_service(&app, builder.to_request()).await;
    let status = resp.status();
    let json: Value = test::read_body_json(resp).await;
    (status, json)
}

/// Full login + 2FA flow; returns (jwt_token, user_id).
async fn login_get_token(
    state: &web::Data<AppState>,
    email: &str,
    password: &str,
) -> (String, String) {
    let (s, r) = post(state, "/auth/login", json!({ "email": email, "password": password })).await;
    assert_eq!(s, StatusCode::OK, "login failed: {:?}", r);
    let challenge_id = r["login_challenge_id"].as_str().unwrap().to_string();

    let (_, email_resp) = get(state, "/dev/email-logs/latest", None).await;
    let code = email_resp["code"].as_str().unwrap().to_string();

    let (s, r) = post(
        state,
        "/auth/verify-2fa",
        json!({ "login_challenge_id": challenge_id, "code": code }),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "2FA verify failed: {:?}", r);
    let token = r["token"].as_str().unwrap().to_string();
    let user_id = r["user"]["id"].as_str().unwrap().to_string();
    (token, user_id)
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[actix_web::test]
async fn test_seed_users() {
    let state = make_state().await;

    let (s, r) = post(&state, "/seed/users", json!({})).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(r["users"].as_array().unwrap().len(), 2);

    // Idempotent: second call returns existing count, not an error.
    let (s2, r2) = post(&state, "/seed/users", json!({})).await;
    assert_eq!(s2, StatusCode::OK);
    assert_eq!(r2["count"], json!(2));
}

#[actix_web::test]
async fn test_login_does_not_return_jwt_immediately() {
    let state = make_state().await;
    post(&state, "/seed/users", json!({})).await;

    let (s, r) = post(
        &state,
        "/auth/login",
        json!({ "email": "admin@example.com", "password": "Admin123!" }),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert!(r.get("token").is_none(), "Login must not return JWT before 2FA");
    assert!(r["login_challenge_id"].as_str().is_some());
}

#[actix_web::test]
async fn test_wrong_password_rejected() {
    let state = make_state().await;
    post(&state, "/seed/users", json!({})).await;

    let (s, _) = post(
        &state,
        "/auth/login",
        json!({ "email": "admin@example.com", "password": "wrong" }),
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[actix_web::test]
async fn test_wrong_2fa_code_rejected() {
    let state = make_state().await;
    post(&state, "/seed/users", json!({})).await;

    let (_, r) = post(
        &state,
        "/auth/login",
        json!({ "email": "admin@example.com", "password": "Admin123!" }),
    )
    .await;
    let challenge_id = r["login_challenge_id"].as_str().unwrap();

    let (s, _) = post(
        &state,
        "/auth/verify-2fa",
        json!({ "login_challenge_id": challenge_id, "code": "000000" }),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[actix_web::test]
async fn test_2fa_code_cannot_be_reused() {
    let state = make_state().await;
    post(&state, "/seed/users", json!({})).await;

    let (_, r) = post(
        &state,
        "/auth/login",
        json!({ "email": "admin@example.com", "password": "Admin123!" }),
    )
    .await;
    let challenge_id = r["login_challenge_id"].as_str().unwrap().to_string();

    let (_, email_r) = get(&state, "/dev/email-logs/latest", None).await;
    let code = email_r["code"].as_str().unwrap().to_string();

    // First use — OK.
    let (s, _) = post(
        &state,
        "/auth/verify-2fa",
        json!({ "login_challenge_id": &challenge_id, "code": &code }),
    )
    .await;
    assert_eq!(s, StatusCode::OK);

    // Second use — rejected.
    let (s2, _) = post(
        &state,
        "/auth/verify-2fa",
        json!({ "login_challenge_id": &challenge_id, "code": &code }),
    )
    .await;
    assert_eq!(s2, StatusCode::BAD_REQUEST);
}

#[actix_web::test]
async fn test_staff_cannot_create_task() {
    let state = make_state().await;
    post(&state, "/seed/users", json!({})).await;
    let (bond_token, _) = login_get_token(&state, "jamesbond@example.com", "Bond007!").await;

    let (s, r) = post_auth(
        &state,
        "/tasks",
        json!({ "title": "Bond's task", "priority": "low" }),
        &bond_token,
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "Staff must not create tasks: {:?}", r);
}

#[actix_web::test]
async fn test_unauthenticated_rejected() {
    let state = make_state().await;

    let (s, _) = get(&state, "/tasks/view-my-tasks", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[actix_web::test]
async fn test_full_workflow() {
    let state = make_state().await;

    // 1. Seed.
    let (s, r) = post(&state, "/seed/users", json!({})).await;
    assert_eq!(s, StatusCode::OK, "{:?}", r);

    // 2. Admin login → JWT.
    let (admin_token, _) = login_get_token(&state, "admin@example.com", "Admin123!").await;

    // 3. Create 5 tasks as admin.
    let priorities = ["high", "medium", "low", "high", "medium"];
    let mut task_ids: Vec<String> = Vec::new();
    for (i, priority) in priorities.iter().enumerate() {
        let (s, r) = post_auth(
            &state,
            "/tasks",
            json!({ "title": format!("Task {}", i + 1), "priority": priority }),
            &admin_token,
        )
        .await;
        assert_eq!(s, StatusCode::OK, "Task {} creation failed: {:?}", i + 1, r);
        task_ids.push(r["task"]["id"].as_str().unwrap().to_string());
    }
    assert_eq!(task_ids.len(), 5);

    // 4. Bond login → JWT + user_id.
    let (bond_token, bond_id) = login_get_token(&state, "jamesbond@example.com", "Bond007!").await;

    // 5. Assign exactly 3 tasks to Bond.
    let (s, r) = post_auth(
        &state,
        "/tasks/assign",
        json!({ "task_ids": &task_ids[0..3], "user_id": bond_id }),
        &admin_token,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "Assign failed: {:?}", r);

    // 6. Bond cannot create a task.
    let (s, _) = post_auth(
        &state,
        "/tasks",
        json!({ "title": "Bond's forbidden task", "priority": "low" }),
        &bond_token,
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // 7. Bond views his tasks — first call → cache miss, exactly 3 tasks.
    let (s, r) = get(&state, "/tasks/view-my-tasks", Some(&bond_token)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(r["cache"]["hit"], json!(false));
    assert_eq!(r["summary"]["total_assigned_tasks"], json!(3));
    assert_eq!(r["tasks"].as_array().unwrap().len(), 3);
    assert_eq!(r["user"]["email"], json!("jamesbond@example.com"));
    assert_eq!(r["user"]["role"], json!("staff"));

    // 8. Same call again → cache hit.
    let (s2, r2) = get(&state, "/tasks/view-my-tasks", Some(&bond_token)).await;
    assert_eq!(s2, StatusCode::OK);
    assert_eq!(r2["cache"]["hit"], json!(true));
    assert_eq!(r2["tasks"].as_array().unwrap().len(), 3);
}

#[actix_web::test]
async fn test_cache_invalidated_on_assign() {
    let state = make_state().await;
    post(&state, "/seed/users", json!({})).await;

    let (admin_token, _) = login_get_token(&state, "admin@example.com", "Admin123!").await;
    let (bond_token, bond_id) = login_get_token(&state, "jamesbond@example.com", "Bond007!").await;

    // Create 2 tasks.
    let mut task_ids: Vec<String> = Vec::new();
    for i in 0..2 {
        let (_, r) = post_auth(
            &state,
            "/tasks",
            json!({ "title": format!("Task {}", i + 1), "priority": "medium" }),
            &admin_token,
        )
        .await;
        task_ids.push(r["task"]["id"].as_str().unwrap().to_string());
    }

    // Assign first task.
    post_auth(
        &state,
        "/tasks/assign",
        json!({ "task_ids": [&task_ids[0]], "user_id": &bond_id }),
        &admin_token,
    )
    .await;

    // View → cache miss, 1 task.
    let (_, r1) = get(&state, "/tasks/view-my-tasks", Some(&bond_token)).await;
    assert_eq!(r1["cache"]["hit"], json!(false));
    assert_eq!(r1["tasks"].as_array().unwrap().len(), 1);

    // View again → cache hit.
    let (_, r2) = get(&state, "/tasks/view-my-tasks", Some(&bond_token)).await;
    assert_eq!(r2["cache"]["hit"], json!(true));

    // Assign second task → must invalidate Bond's cache.
    post_auth(
        &state,
        "/tasks/assign",
        json!({ "task_ids": [&task_ids[1]], "user_id": &bond_id }),
        &admin_token,
    )
    .await;

    // View → cache miss again, now 2 tasks.
    let (_, r3) = get(&state, "/tasks/view-my-tasks", Some(&bond_token)).await;
    assert_eq!(
        r3["cache"]["hit"],
        json!(false),
        "Cache must be cleared after new assignment"
    );
    assert_eq!(r3["tasks"].as_array().unwrap().len(), 2);
}
