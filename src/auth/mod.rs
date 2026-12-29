pub mod crypto;

use axum::extract::FromRequestParts;
use axum::http::header::{self, HeaderMap};
use axum::http::request::Parts;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::app::AppState;
use crate::db::{queries, seeder};

pub const SESSION_COOKIE_NAME: &str = "phien_en_session";
pub const USER_DISPLAY_COOKIE_NAME: &str = "phien_en_user";
pub const SESSION_TTL_SECS: i64 = 60 * 60 * 24 * 30; // 30 days

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserAccount {
    pub id: Uuid,
    pub username: String,
    pub display_name: String,
    pub password_hash: String,
    pub created_at: DateTime<Utc>,
}

/// Authenticated request context carrying the logged-in user and PostgreSQL pool.
#[derive(Clone)]
pub struct CurrentUser {
    pub account: UserAccount,
    pub pool: PgPool,
}

impl CurrentUser {
    pub fn user_id(&self) -> Uuid {
        self.account.id
    }
}

/// Stateless PostgreSQL-backed authentication manager (zero RAM user/store caching).
pub struct AuthManager {
    pool: PgPool,
    session_secret: String,
    invite_code: String,
    max_users: usize,
}

impl AuthManager {
    pub fn new(pool: PgPool) -> Self {
        let session_secret = resolve_session_secret();
        let invite_code = std::env::var("INVITE_CODE")
            .unwrap_or_default()
            .trim()
            .to_string();
        let max_users = std::env::var("MAX_USERS")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|&n| n > 0)
            .unwrap_or(20);

        Self {
            pool,
            session_secret,
            invite_code,
            max_users,
        }
    }

    pub async fn user_count(&self) -> usize {
        queries::count_users(&self.pool).await.unwrap_or(0)
    }

    pub fn requires_invite_code(&self) -> bool {
        !self.invite_code.is_empty()
    }

    pub async fn register(
        &self,
        raw_username: &str,
        raw_display_name: &str,
        password: &str,
        provided_invite: &str,
    ) -> Result<UserAccount, String> {
        let username = raw_username.trim().to_ascii_lowercase();
        if username.len() < 3 || username.len() > 24 {
            return Err("Tên đăng nhập phải dài từ 3 đến 24 ký tự.".to_string());
        }
        if !username
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
        {
            return Err(
                "Tên đăng nhập chỉ được dùng chữ cái không dấu, số, '_' hoặc '-'.".to_string(),
            );
        }
        if password.len() < 6 {
            return Err("Mật khẩu phải có ít nhất 6 ký tự.".to_string());
        }

        if !self.invite_code.is_empty() && provided_invite.trim() != self.invite_code {
            return Err("Mã mời đăng ký không đúng.".to_string());
        }

        let current_count = queries::count_users(&self.pool)
            .await
            .map_err(|e| format!("Không thể kiểm tra danh sách tài khoản: {e}"))?;
        if current_count >= self.max_users {
            return Err(format!(
                "Hệ thống đã đạt giới hạn tối đa {} tài khoản.",
                self.max_users
            ));
        }

        if queries::find_user_by_username(&self.pool, &username)
            .await
            .map_err(|e| format!("Không thể kiểm tra tài khoản: {e}"))?
            .is_some()
        {
            return Err(format!("Tên đăng nhập '{username}' đã tồn tại."));
        }

        let display_name = if raw_display_name.trim().is_empty() {
            username.clone()
        } else {
            raw_display_name.trim().to_string()
        };

        let account = UserAccount {
            id: Uuid::new_v4(),
            username,
            display_name,
            password_hash: crypto::hash_password(password),
            created_at: Utc::now(),
        };

        queries::insert_user(&self.pool, &account)
            .await
            .map_err(|e| format!("Không thể lưu tài khoản lên cơ sở dữ liệu: {e}"))?;

        if let Err(err) = seeder::seed_user_vocab_if_missing(&self.pool, account.id).await {
            tracing::warn!(
                "Cảnh báo lỗi nạp thư viện từ vựng mặc định cho user {}: {err}",
                account.username
            );
        }

        Ok(account)
    }

    pub async fn authenticate(
        &self,
        raw_username: &str,
        password: &str,
    ) -> Result<UserAccount, String> {
        let username = raw_username.trim().to_ascii_lowercase();
        let found = queries::find_user_by_username(&self.pool, &username)
            .await
            .map_err(|e| format!("Không thể kết nối cơ sở dữ liệu khi đăng nhập: {e}"))?;

        let Some(user) = found else {
            return Err("Sai tên đăng nhập hoặc mật khẩu.".to_string());
        };

        if !crypto::verify_password(password, &user.password_hash) {
            return Err("Sai tên đăng nhập hoặc mật khẩu.".to_string());
        }

        Ok(user)
    }

    pub fn create_session_token(&self, user_id: Uuid) -> String {
        let exp = Utc::now().timestamp() + SESSION_TTL_SECS;
        crypto::sign_session_token(user_id, exp, self.session_secret.as_bytes())
    }

    pub fn verify_session_token(&self, token: &str) -> Option<Uuid> {
        crypto::verify_session_token(
            token.trim(),
            self.session_secret.as_bytes(),
            Utc::now().timestamp(),
        )
    }

    pub async fn authenticate_headers(&self, headers: &HeaderMap) -> Option<UserAccount> {
        let cookie_str = headers.get(header::COOKIE)?.to_str().ok()?;
        let token = extract_cookie(cookie_str, SESSION_COOKIE_NAME)?;
        let user_id = self.verify_session_token(&token)?;

        match queries::find_user_by_id(&self.pool, user_id).await {
            Ok(user) => user,
            Err(err) => {
                tracing::error!("Lỗi truy vấn user {user_id} từ PostgreSQL: {err}");
                None
            }
        }
    }

    /// Idempotently seeds any missing curated library decks (32 decks · 1,390 words)
    /// directly in PostgreSQL without overwriting custom decks or SRS progress.
    pub async fn seed_vocab_for_user(&self, user_id: Uuid) -> Result<seeder::SeedReport, String> {
        seeder::seed_user_vocab_if_missing(&self.pool, user_id).await
    }
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        if let Some(account) = state.auth.authenticate_headers(&parts.headers).await {
            return Ok(CurrentUser {
                account,
                pool: state.pool.clone(),
            });
        }

        let path = parts.uri.path();
        let wants_json = parts
            .headers
            .get(header::ACCEPT)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.contains("application/json"))
            .unwrap_or(false)
            || path.starts_with("/api/");

        if wants_json {
            return Err((
                StatusCode::UNAUTHORIZED,
                axum::Json(serde_json::json!({
                    "error": "Phiên đăng nhập đã hết hạn. Vui lòng đăng nhập lại."
                })),
            )
                .into_response());
        }

        let is_htmx = parts.headers.contains_key("hx-request");
        let next_raw = parts
            .uri
            .path_and_query()
            .map(|pq| pq.as_str())
            .unwrap_or("/");
        let login_url = if next_raw == "/" || next_raw.is_empty() {
            "/login".to_string()
        } else {
            format!("/login?next={}", url_encode(next_raw))
        };

        if is_htmx {
            let mut resp = StatusCode::UNAUTHORIZED.into_response();
            if let Ok(v) = header::HeaderValue::from_str(&login_url) {
                resp.headers_mut()
                    .insert(header::HeaderName::from_static("hx-redirect"), v);
            }
            return Err(resp);
        }

        Err(Redirect::to(&login_url).into_response())
    }
}

pub fn extract_cookie(cookie_header: &str, name: &str) -> Option<String> {
    for part in cookie_header.split(';') {
        let trimmed = part.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            if k.trim() == name {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

pub fn is_https_request(headers: &HeaderMap) -> bool {
    if let Ok(flag) = std::env::var("COOKIE_SECURE") {
        let lower = flag.trim().to_ascii_lowercase();
        if lower == "true" || lower == "1" {
            return true;
        }
        if lower == "false" || lower == "0" {
            return false;
        }
    }
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.eq_ignore_ascii_case("https"))
        .unwrap_or(false)
}

pub fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn resolve_session_secret() -> String {
    if let Ok(env_secret) = std::env::var("SESSION_SECRET") {
        let trimmed = env_secret.trim();
        if trimmed.len() >= 16 {
            return trimmed.to_string();
        }
    }
    tracing::warn!(
        "SESSION_SECRET chưa được cấu hình (hoặc ngắn hơn 16 ký tự) — đang dùng khóa tạm thời cho phiên chạy hiện tại."
    );
    crypto::generate_random_secret()
}
