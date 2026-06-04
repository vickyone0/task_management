pub mod auth;
pub mod cache;
pub mod config;
pub mod errors;
pub mod handlers;
pub mod models;
pub mod state;

use actix_web::web;
use handlers::{auth_handler, dev_handler, seed_handler, task_handler};

pub fn configure_app(cfg: &mut web::ServiceConfig) {
    cfg.route("/seed/users", web::post().to(seed_handler::seed_users))
        .route("/auth/login", web::post().to(auth_handler::login))
        .route("/auth/verify-2fa", web::post().to(auth_handler::verify_2fa))
        .route(
            "/dev/email-logs/latest",
            web::get().to(dev_handler::get_latest_email),
        )
        .route("/tasks", web::post().to(task_handler::create_task))
        .route("/tasks/assign", web::post().to(task_handler::assign_tasks))
        .route(
            "/tasks/view-my-tasks",
            web::get().to(task_handler::view_my_tasks),
        );
}
