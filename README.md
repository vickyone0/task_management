# Task Management API

A REST API built with Rust and Actix-web 4 featuring two-factor authentication, role-based access control, and an in-memory task cache.

## Tech Stack

- **Runtime**: Rust + Actix-web 4
- **Database**: SQLite via SQLx 0.7
- **Auth**: JWT (jsonwebtoken) + 2FA (TOTP-style 6-digit codes via SHA-256)
- **Password hashing**: Argon2
- **Cache**: DashMap (in-memory, per-user)

## Setup

### Prerequisites

- Rust (stable)
- `sqlx-cli` for migrations (optional — migrations run automatically on startup)

```bash
cargo install sqlx-cli --no-default-features --features sqlite
```

### Environment

Copy `.env.example` to `.env` and set your values:

```bash
cp .env.example .env
```

```env
DATABASE_URL=sqlite:./task_management.db
JWT_SECRET=change-this-to-a-long-random-secret-in-production
RUST_LOG=task_management=info
```

### Run

```bash
cargo run
```

Server starts on `http://0.0.0.0:3000`. Migrations run automatically on startup.

## Roles

| Role    | Permissions                              |
|---------|------------------------------------------|
| `admin` | Create tasks, assign tasks, view tasks   |
| `staff` | View own assigned tasks only             |

## API Endpoints

### Seed Users (dev)

```
POST /seed/users
```

Creates two default users (no-op if already seeded):

| Email                    | Password   | Role    |
|--------------------------|------------|---------|
| admin@example.com        | Admin123!  | admin   |
| jamesbond@example.com    | Bond007!   | staff   |

---

### Login

```
POST /auth/login
Content-Type: application/json

{
  "email": "admin@example.com",
  "password": "Admin123!"
}
```

Response:
```json
{
  "login_challenge_id": "<uuid>",
  "message": "Verification code sent. Use GET /dev/email-logs/latest to retrieve it."
}
```

---

### Verify 2FA

```
POST /auth/verify-2fa
Content-Type: application/json

{
  "login_challenge_id": "<uuid>",
  "code": "049907"
}
```

Response:
```json
{
  "token": "<jwt>",
  "token_type": "Bearer",
  "user": { "id": "...", "email": "...", "role": "admin" }
}
```

Codes expire in **5 minutes** and are single-use.

---

### Get Latest 2FA Code (dev)

```
GET /dev/email-logs/latest
```

Returns the most recently sent 2FA code. Intended for development/testing only.

---

### Create Task (admin only)

```
POST /tasks
Authorization: Bearer <token>
Content-Type: application/json

{
  "title": "Fix login bug",
  "description": "Investigate 2FA timeout",
  "priority": "high"
}
```

`priority`: `high` | `medium` (default) | `low`

---

### Assign Tasks (admin only)

```
POST /tasks/assign
Authorization: Bearer <token>
Content-Type: application/json

{
  "task_ids": ["<task_uuid>"],
  "user_id": "<user_uuid>"
}
```

Invalidates the assignee's task cache on success.

---

### View My Tasks (authenticated)

```
GET /tasks/view-my-tasks
Authorization: Bearer <token>
```

Returns tasks assigned to the authenticated user. Results are cached in-memory; `cache.hit` in the response indicates whether the result was served from cache.

---

## Example Flow (curl)

```bash
# 1. Seed users
curl -s -X POST http://localhost:3000/seed/users | python3 -m json.tool

# 2. Login
CHALLENGE=$(curl -s -X POST http://localhost:3000/auth/login \
  -H "Content-Type: application/json" \
  -d '{"email":"admin@example.com","password":"Admin123!"}' | python3 -c "import sys,json; print(json.load(sys.stdin)['login_challenge_id'])")

# 3. Get 2FA code
CODE=$(curl -s http://localhost:3000/dev/email-logs/latest | python3 -c "import sys,json; print(json.load(sys.stdin)['code'])")

# 4. Verify and get token
TOKEN=$(curl -s -X POST http://localhost:3000/auth/verify-2fa \
  -H "Content-Type: application/json" \
  -d "{\"login_challenge_id\":\"$CHALLENGE\",\"code\":\"$CODE\"}" | python3 -c "import sys,json; print(json.load(sys.stdin)['token'])")

# 5. Create a task
curl -s -X POST http://localhost:3000/tasks \
  -H "Content-Type: application/json" \
  -H "Authorization: Bearer $TOKEN" \
  -d '{"title":"Fix login bug","priority":"high"}' | python3 -m json.tool
```

## Running Tests

```bash
cargo test
```

Integration tests in `tests/integration_test.rs` spin up a real in-memory SQLite database (no mocks).

## Database Schema

| Table             | Description                              |
|-------------------|------------------------------------------|
| `users`           | User accounts with role                  |
| `tasks`           | Tasks with status, priority, assignments |
| `login_challenges`| 2FA challenge codes (hashed, single-use) |
| `email_logs`      | Simulated email log for 2FA codes        |
