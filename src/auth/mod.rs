pub mod crypto;

use std::collections::HashMap;
use std::fs;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use axum::extract::FromRequestParts;
use axum::http::header::{self, HeaderMap};
use axum::http::request::Parts;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::app::AppState;
use crate::cache::memory::InMemoryCache;
use crate::cache::VocabRepository;
use crate::db::{queries, seeder, DbWriter};
use crate::listening::store::ListeningStore;
use crate::reading::store::ReadingStore;
use crate::speaking::store::SpeakingStore;
use crate::writing::store::WritingStore;

pub const SESSION_COOKIE_NAME: &str = "phien_en_session";
pub const USER_DISPLAY_COOKIE_NAME: &str = "phien_en_user";
pub const SESSION_TTL_SECS: i64 = 30 * 24 * 60 * 60; // 30 days

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserAccount {
    pub id: Uuid,
    pub username: String,
    pub display_name: String,
    pub password_hash: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct UsersFileData {
    version: u32,
    users: Vec<UserAccount>,
}

/// Isolated per-user storage bundle across all 5 learning skills.
#[derive(Clone)]
pub struct UserStores {
    pub repo: Arc<dyn VocabRepository>,
    pub listening: Arc<ListeningStore>,
    pub speaking: Arc<SpeakingStore>,
    pub writing: Arc<WritingStore>,
    pub reading: Arc<ReadingStore>,
}

/// Authenticated user + their isolated per-user stores, extracted automatically by Axum.
#[derive(Clone)]
pub struct CurrentUser {
    pub account: UserAccount,
    pub stores: Arc<UserStores>,
}

impl Deref for CurrentUser {
    type Target = UserStores;

    fn deref(&self) -> &Self::Target {
        &self.stores
    }
}

/// Manages user accounts, signed sessions, and lazy-loaded per-user stores.
#[derive(Clone)]
pub struct AuthManager {
    data_dir: PathBuf,
    users_path: Option<PathBuf>,
    users: Arc<RwLock<Vec<UserAccount>>>,
    stores_cache: Arc<RwLock<HashMap<Uuid, Arc<UserStores>>>>,
    init_lock: Arc<tokio::sync::Mutex<()>>,
    session_secret: Arc<Vec<u8>>,
    db_pool: Option<PgPool>,
}

impl AuthManager {
    pub fn in_memory() -> Self {
        Self {
            data_dir: PathBuf::from("data"),
            users_path: None,
            users: Arc::new(RwLock::new(Vec::new())),
            stores_cache: Arc::new(RwLock::new(HashMap::new())),
            init_lock: Arc::new(tokio::sync::Mutex::new(())),
            session_secret: Arc::new(crypto::generate_random_secret().into_bytes()),
            db_pool: None,
        }
    }

    pub fn open(data_dir: impl Into<PathBuf>) -> Self {
        let data_dir = data_dir.into();
        let _ = fs::create_dir_all(&data_dir);

        let users_path = data_dir.join("users.json");
        let users = if users_path.exists() {
            fs::read_to_string(&users_path)
                .ok()
                .and_then(|raw| serde_json::from_str::<UsersFileData>(&raw).ok())
                .map(|d| d.users)
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        let secret = load_or_create_secret(&data_dir);

        Self {
            data_dir,
            users_path: Some(users_path),
            users: Arc::new(RwLock::new(users)),
            stores_cache: Arc::new(RwLock::new(HashMap::new())),
            init_lock: Arc::new(tokio::sync::Mutex::new(())),
            session_secret: Arc::new(secret.into_bytes()),
            db_pool: None,
        }
    }

    /// Initializes AuthManager backed by Supabase PostgreSQL if `pool` is `Some`,
    /// otherwise falls back cleanly to local per-user JSON files in `data_dir`.
    pub async fn open_with_db(data_dir: impl Into<PathBuf>, pool: Option<PgPool>) -> Self {
        let data_dir = data_dir.into();
        let Some(pg_pool) = pool else {
            return Self::open(data_dir);
        };

        let users = queries::load_all_users(&pg_pool).await.unwrap_or_else(|err| {
            tracing::error!("Không thể nạp danh sách users từ PostgreSQL: {err}");
            Vec::new()
        });
        tracing::info!("Đã nạp {} tài khoản từ Supabase PostgreSQL.", users.len());

        let _ = fs::create_dir_all(&data_dir);
        let secret = load_or_create_secret(&data_dir);

        Self {
            data_dir,
            users_path: None,
            users: Arc::new(RwLock::new(users)),
            stores_cache: Arc::new(RwLock::new(HashMap::new())),
            init_lock: Arc::new(tokio::sync::Mutex::new(())),
            session_secret: Arc::new(secret.into_bytes()),
            db_pool: Some(pg_pool),
        }
    }

    fn persist_users(&self) {
        let Some(path) = self.users_path.as_ref() else {
            return;
        };
        let snapshot = {
            let guard = self.users.read().expect("users RwLock poisoned");
            UsersFileData {
                version: 1,
                users: guard.clone(),
            }
        };
        if let Err(err) = write_json_atomic(path, &snapshot) {
            tracing::error!("Không thể lưu danh sách tài khoản ra {}: {err}", path.display());
        }
    }

    pub fn user_count(&self) -> usize {
        self.users.read().expect("users RwLock poisoned").len()
    }

    pub fn requires_invite_code(&self) -> bool {
        effective_invite_code().is_some()
    }

    pub fn max_users_limit(&self) -> Option<usize> {
        std::env::var("MAX_USERS")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|&n| n > 0)
    }

    pub async fn register(
        &self,
        raw_username: &str,
        raw_display_name: &str,
        password: &str,
        invite_code: &str,
    ) -> Result<UserAccount, String> {
        if let Some(required_code) = effective_invite_code() {
            if !crypto::ct_eq(invite_code.trim().as_bytes(), required_code.as_bytes()) {
                return Err("Mã mời không đúng. Hãy kiểm tra lại mã mời từ chủ trang web.".to_string());
            }
        }

        let username = raw_username.trim().to_ascii_lowercase();
        if username.len() < 3 || username.len() > 24 {
            return Err("Tên đăng nhập phải từ 3 đến 24 ký tự.".to_string());
        }
        if !username
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
        {
            return Err(
                "Tên đăng nhập chỉ được gồm chữ thường (a-z), số (0-9), gạch dưới (_) hoặc gạch ngang (-)."
                    .to_string(),
            );
        }

        if password.len() < 6 {
            return Err("Mật khẩu phải có ít nhất 6 ký tự.".to_string());
        }
        if password.len() > 128 {
            return Err("Mật khẩu quá dài.".to_string());
        }

        let display_name = if raw_display_name.trim().is_empty() {
            username.clone()
        } else {
            raw_display_name.trim().chars().take(40).collect()
        };

        let password_hash = crypto::hash_password(password);

        // Refresh user list from PostgreSQL before checking MAX_USERS & duplicates
        if let Some(pool) = self.db_pool.as_ref() {
            if let Ok(fresh_users) = queries::load_all_users(pool).await {
                let mut guard = self.users.write().expect("users RwLock poisoned");
                *guard = fresh_users;
            }
        }

        let (account, is_first_user) = {
            let guard = self.users.read().expect("users RwLock poisoned");
            if let Some(limit) = self.max_users_limit() {
                if guard.len() >= limit {
                    return Err(format!(
                        "Trang web đã đạt giới hạn tối đa {limit} tài khoản."
                    ));
                }
            }
            if guard.iter().any(|u| u.username == username) {
                return Err("Tên đăng nhập này đã được sử dụng. Hãy chọn tên khác.".to_string());
            }

            let is_first = guard.is_empty();
            let account = UserAccount {
                id: Uuid::new_v4(),
                username,
                display_name,
                password_hash,
                created_at: Utc::now(),
            };
            (account, is_first)
        };

        // Persist durably to PostgreSQL first if configured, and seed 32 curated decks immediately
        if let Some(pool) = self.db_pool.as_ref() {
            queries::insert_user(pool, &account)
                .await
                .map_err(|e| format!("Không thể lưu tài khoản lên cơ sở dữ liệu: {e}"))?;
            if let Err(err) = seeder::seed_user_vocab_if_missing(pool, account.id).await {
                tracing::error!(
                    "Cảnh báo: không thể seed từ vựng ngay khi đăng ký {}: {err}",
                    account.username
                );
            }
        }

        {
            let mut guard = self.users.write().expect("users RwLock poisoned");
            guard.push(account.clone());
        }

        self.persist_users();

        // Preserve any legacy single-user local JSON files for the very first registered user!
        if is_first_user && self.users_path.is_some() {
            self.migrate_legacy_data_to_user(account.id);
        }

        Ok(account)
    }

    pub async fn authenticate(
        &self,
        raw_username: &str,
        password: &str,
    ) -> Result<UserAccount, String> {
        let username = raw_username.trim().to_ascii_lowercase();

        // Always verify against live Supabase public.users when PostgreSQL is configured
        let user_opt = if let Some(pool) = self.db_pool.as_ref() {
            match queries::find_user_by_username(pool, &username).await {
                Ok(Some(found)) => {
                    let mut guard = self.users.write().expect("users RwLock poisoned");
                    if !guard.iter().any(|u| u.id == found.id) {
                        guard.push(found.clone());
                    }
                    Some(found)
                }
                Ok(None) => None,
                Err(err) => {
                    tracing::error!("Lỗi truy vấn user khi đăng nhập: {err}");
                    return Err(
                        "Tạm thời không kết nối được cơ sở dữ liệu. Vui lòng thử đăng nhập lại sau vài giây."
                            .to_string(),
                    );
                }
            }
        } else {
            let guard = self.users.read().expect("users RwLock poisoned");
            guard.iter().find(|u| u.username == username).cloned()
        };

        let Some(user) = user_opt else {
            return Err("Tên đăng nhập hoặc mật khẩu không đúng.".to_string());
        };
        if !crypto::verify_password(password, &user.password_hash) {
            return Err("Tên đăng nhập hoặc mật khẩu không đúng.".to_string());
        }
        Ok(user)
    }

    pub async fn get_user(&self, user_id: Uuid) -> Option<UserAccount> {
        if let Some(cached) = self
            .users
            .read()
            .expect("users RwLock poisoned")
            .iter()
            .find(|u| u.id == user_id)
            .cloned()
        {
            return Some(cached);
        }

        if let Some(pool) = self.db_pool.as_ref() {
            if let Ok(Some(found)) = queries::find_user_by_id(pool, user_id).await {
                let mut guard = self.users.write().expect("users RwLock poisoned");
                if !guard.iter().any(|u| u.id == found.id) {
                    guard.push(found.clone());
                }
                return Some(found);
            }
        }
        None
    }

    pub fn create_session_token(&self, user_id: Uuid) -> String {
        let exp = Utc::now().timestamp() + SESSION_TTL_SECS;
        crypto::sign_session_token(user_id, exp, &self.session_secret)
    }

    pub async fn authenticate_headers(&self, headers: &HeaderMap) -> Option<UserAccount> {
        let token = extract_cookie(headers, SESSION_COOKIE_NAME)?;
        let now = Utc::now().timestamp();
        let user_id = crypto::verify_session_token(&token, &self.session_secret, now)?;
        self.get_user(user_id).await
    }

    /// Re-seeds any missing library vocabulary decks for `user_id` and invalidates cached stores.
    pub async fn seed_vocab_for_user(&self, user_id: Uuid) -> Result<seeder::SeedReport, String> {
        let _guard = self.init_lock.lock().await;
        if let Some(pool) = self.db_pool.as_ref() {
            let report = seeder::seed_user_vocab_if_missing(pool, user_id).await?;
            self.stores_cache
                .write()
                .expect("stores_cache RwLock poisoned")
                .remove(&user_id);
            Ok(report)
        } else {
            let stores = self.stores_for_user_inner(user_id).await?;
            let stats = stores.repo.reset_to_seed();
            Ok(seeder::SeedReport {
                decks_added: stats.decks_count,
                cards_added: stats.cards_count,
                total_decks: stats.decks_count,
                total_cards: stats.cards_count,
            })
        }
    }

    /// Returns (and caches) the isolated 5 stores for `user_id`, strictly single-flight.
    /// NEVER caches partial/empty stores if any PostgreSQL query fails!
    pub async fn stores_for_user(&self, user_id: Uuid) -> Result<Arc<UserStores>, String> {
        if let Some(existing) = self
            .stores_cache
            .read()
            .expect("stores_cache RwLock poisoned")
            .get(&user_id)
            .cloned()
        {
            return Ok(existing);
        }

        let _lock = self.init_lock.lock().await;
        self.stores_for_user_inner(user_id).await
    }

    async fn stores_for_user_inner(&self, user_id: Uuid) -> Result<Arc<UserStores>, String> {
        if let Some(existing) = self
            .stores_cache
            .read()
            .expect("stores_cache RwLock poisoned")
            .get(&user_id)
            .cloned()
        {
            return Ok(existing);
        }

        let stores = if let Some(pool) = self.db_pool.as_ref() {
            // 1. Ensure all 32 curated library decks (1,390 words) exist in Supabase synchronously
            seeder::seed_user_vocab_if_missing(pool, user_id).await?;

            // 2. Load sequentially using a single pooled connection — fail fast instead of caching empty state!
            let vocab_loaded = queries::load_vocab(pool, user_id).await?;
            let listen_loaded = queries::load_listening(pool, user_id).await?;
            let speak_loaded = queries::load_speaking(pool, user_id).await?;
            let write_loaded = queries::load_writing(pool, user_id).await?;
            let read_loaded = queries::load_reading(pool, user_id).await?;

            let writer = DbWriter::spawn(pool.clone(), user_id);

            Arc::new(UserStores {
                repo: Arc::new(InMemoryCache::from_db(vocab_loaded, writer.clone())),
                listening: Arc::new(ListeningStore::from_db(listen_loaded, writer.clone())),
                speaking: Arc::new(SpeakingStore::from_db(speak_loaded, writer.clone())),
                writing: Arc::new(WritingStore::from_db(write_loaded, writer.clone())),
                reading: Arc::new(ReadingStore::from_db(read_loaded, writer)),
            })
        } else if self.users_path.is_some() {
            let user_dir = self.data_dir.join("users").join(user_id.to_string());
            let _ = fs::create_dir_all(&user_dir);
            Arc::new(UserStores {
                repo: Arc::new(InMemoryCache::open_or_seed(user_dir.join("vocab_state.json"))),
                listening: Arc::new(ListeningStore::open_or_seed(
                    user_dir.join("listening_lessons.json"),
                )),
                speaking: Arc::new(SpeakingStore::open_or_create(
                    user_dir.join("speaking_sessions.json"),
                )),
                writing: Arc::new(WritingStore::open_or_seed(
                    user_dir.join("writing_lessons.json"),
                )),
                reading: Arc::new(ReadingStore::open_or_create(
                    user_dir.join("reading_state.json"),
                )),
            })
        } else {
            Arc::new(UserStores {
                repo: Arc::new(InMemoryCache::with_seed_data()),
                listening: Arc::new(ListeningStore::in_memory()),
                speaking: Arc::new(SpeakingStore::in_memory()),
                writing: Arc::new(WritingStore::in_memory()),
                reading: Arc::new(ReadingStore::in_memory()),
            })
        };

        let mut guard = self
            .stores_cache
            .write()
            .expect("stores_cache RwLock poisoned");
        Ok(guard
            .entry(user_id)
            .or_insert_with(|| stores.clone())
            .clone())
    }

    fn migrate_legacy_data_to_user(&self, user_id: Uuid) {
        let legacy_files = [
            "vocab_state.json",
            "listening_lessons.json",
            "speaking_sessions.json",
            "writing_lessons.json",
            "reading_state.json",
        ];
        let user_dir = self.data_dir.join("users").join(user_id.to_string());
        let mut migrated = 0usize;

        for name in legacy_files {
            let src = self.data_dir.join(name);
            let dst = user_dir.join(name);
            if src.exists() && !dst.exists() {
                if fs::create_dir_all(&user_dir).is_ok() && fs::copy(&src, &dst).is_ok() {
                    migrated += 1;
                }
            }
        }

        if migrated > 0 {
            tracing::info!(
                "Đã tự động chuyển {migrated} file dữ liệu cũ sang tài khoản đầu tiên ({user_id})"
            );
        }
    }
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        if let Some(default_user) = state.test_default_user.as_ref() {
            return Ok(default_user.clone());
        }

        if let Some(account) = state.auth.authenticate_headers(&parts.headers).await {
            match state.auth.stores_for_user(account.id).await {
                Ok(stores) => return Ok(CurrentUser { account, stores }),
                Err(err) => {
                    tracing::error!(
                        "Lỗi tải dữ liệu từ Supabase cho user {}: {err}",
                        account.username
                    );
                    return Err((
                        StatusCode::SERVICE_UNAVAILABLE,
                        format!("Tạm thời không kết nối được cơ sở dữ liệu ({err}). Vui lòng tải lại trang sau vài giây."),
                    )
                        .into_response());
                }
            }
        }

        // Unauthenticated: respond appropriately for HTMX, JSON fetch, or browser navigation
        if parts.headers.contains_key("hx-request") {
            let mut resp = StatusCode::OK.into_response();
            resp.headers_mut()
                .insert("hx-redirect", "/login".parse().unwrap());
            return Err(resp);
        }

        let accept = parts
            .headers
            .get(header::ACCEPT)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let content_type = parts
            .headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let path = parts.uri.path();

        let is_api_like = accept.contains("application/json")
            || content_type.contains("application/json")
            || path.starts_with("/api/");

        if is_api_like {
            return Err((
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({
                    "error": "Phiên đăng nhập đã hết hạn. Vui lòng tải lại trang để đăng nhập."
                })),
            )
                .into_response());
        }

        let next_raw = parts
            .uri
            .path_and_query()
            .map(|pq| pq.as_str())
            .unwrap_or("/");
        let redirect_target = if next_raw == "/" || next_raw.is_empty() {
            "/login".to_string()
        } else {
            format!("/login?next={}", url_encode(next_raw))
        };

        Err(Redirect::to(&redirect_target).into_response())
    }
}

pub fn extract_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    for val in headers.get_all(header::COOKIE) {
        let Ok(cookie_str) = val.to_str() else {
            continue;
        };
        for pair in cookie_str.split(';') {
            let trimmed = pair.trim();
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim() == name {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    None
}

pub fn is_https_request(headers: &HeaderMap) -> bool {
    if let Ok(v) = std::env::var("COOKIE_SECURE") {
        let low = v.trim().to_ascii_lowercase();
        if matches!(low.as_str(), "1" | "true" | "yes") {
            return true;
        }
        if matches!(low.as_str(), "0" | "false" | "no") {
            return false;
        }
    }
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.eq_ignore_ascii_case("https"))
        .unwrap_or(false)
}

pub fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn effective_invite_code() -> Option<String> {
    std::env::var("INVITE_CODE")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn load_or_create_secret(data_dir: &Path) -> String {
    if let Ok(env_secret) = std::env::var("SESSION_SECRET") {
        let trimmed = env_secret.trim();
        if trimmed.len() >= 16 {
            return trimmed.to_string();
        }
    }

    let secret_path = data_dir.join(".session_secret");
    if let Ok(existing) = fs::read_to_string(&secret_path) {
        let trimmed = existing.trim();
        if trimmed.len() >= 16 {
            return trimmed.to_string();
        }
    }

    let generated = crypto::generate_random_secret();
    let _ = fs::write(&secret_path, &generated);
    generated
}

fn write_json_atomic<T: Serialize>(path: &Path, data: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let json = serde_json::to_string_pretty(data).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok(())
}
