use axum::extract::{Form, Query, State};
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Json;
use serde::Deserialize;

use crate::app::AppState;
use crate::auth::{
    is_https_request, url_encode, CurrentUser, SESSION_COOKIE_NAME, SESSION_TTL_SECS,
    USER_DISPLAY_COOKIE_NAME,
};
use crate::templates::{HtmlTemplate, LoginTemplate, RegisterTemplate};

#[derive(Debug, Default, Deserialize)]
pub struct AuthNextQuery {
    #[serde(default)]
    pub next: String,
}

#[derive(Debug, Deserialize)]
pub struct LoginForm {
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub next: String,
}

#[derive(Debug, Deserialize)]
pub struct RegisterForm {
    pub username: String,
    #[serde(default)]
    pub display_name: String,
    pub password: String,
    #[serde(default)]
    pub confirm_password: String,
    #[serde(default)]
    pub invite_code: String,
}

fn sanitize_next_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('/') && !trimmed.starts_with("//") && !trimmed.starts_with("/login") {
        trimmed.to_string()
    } else {
        "/".to_string()
    }
}

fn build_session_redirect(
    token: &str,
    display_name: &str,
    secure: bool,
    target: &str,
) -> Response {
    let secure_attr = if secure { "; Secure" } else { "" };
    let session_cookie = format!(
        "{SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={SESSION_TTL_SECS}{secure_attr}"
    );
    let display_cookie = format!(
        "{USER_DISPLAY_COOKIE_NAME}={}; SameSite=Lax; Path=/; Max-Age={SESSION_TTL_SECS}{secure_attr}",
        url_encode(display_name)
    );

    let mut resp = Redirect::to(target).into_response();
    if let Ok(v) = HeaderValue::from_str(&session_cookie) {
        resp.headers_mut().append(header::SET_COOKIE, v);
    }
    if let Ok(v) = HeaderValue::from_str(&display_cookie) {
        resp.headers_mut().append(header::SET_COOKIE, v);
    }
    resp
}

pub async fn login_page(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuthNextQuery>,
) -> Response {
    if state.auth.authenticate_headers(&headers).await.is_some() {
        return Redirect::to(&sanitize_next_url(&query.next)).into_response();
    }

    let has_users = state.auth.user_count().await > 0;
    HtmlTemplate(LoginTemplate {
        next: sanitize_next_url(&query.next),
        prefill_username: String::new(),
        error_message: String::new(),
        has_users,
    })
    .into_response()
}

pub async fn login_submit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<LoginForm>,
) -> Response {
    let next = sanitize_next_url(&form.next);
    match state
        .auth
        .authenticate(&form.username, &form.password)
        .await
    {
        Ok(account) => {
            let token = state.auth.create_session_token(account.id);
            let secure = is_https_request(&headers);
            build_session_redirect(&token, &account.display_name, secure, &next)
        }
        Err(msg) => {
            let has_users = state.auth.user_count().await > 0;
            HtmlTemplate(LoginTemplate {
                next,
                prefill_username: form.username.trim().to_string(),
                error_message: msg,
                has_users,
            })
            .into_response()
        }
    }
}

pub async fn register_page(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if state.auth.authenticate_headers(&headers).await.is_some() {
        return Redirect::to("/").into_response();
    }

    let is_first_user = state.auth.user_count().await == 0;
    HtmlTemplate(RegisterTemplate {
        prefill_username: String::new(),
        prefill_display_name: String::new(),
        error_message: String::new(),
        requires_invite: state.auth.requires_invite_code(),
        is_first_user,
    })
    .into_response()
}

pub async fn register_submit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<RegisterForm>,
) -> Response {
    if form.password != form.confirm_password {
        let is_first_user = state.auth.user_count().await == 0;
        return HtmlTemplate(RegisterTemplate {
            prefill_username: form.username.trim().to_string(),
            prefill_display_name: form.display_name.trim().to_string(),
            error_message: "Mật khẩu xác nhận không khớp.".to_string(),
            requires_invite: state.auth.requires_invite_code(),
            is_first_user,
        })
        .into_response();
    }

    match state
        .auth
        .register(
            &form.username,
            &form.display_name,
            &form.password,
            &form.invite_code,
        )
        .await
    {
        Ok(account) => {
            let token = state.auth.create_session_token(account.id);
            let secure = is_https_request(&headers);
            build_session_redirect(&token, &account.display_name, secure, "/")
        }
        Err(msg) => {
            let is_first_user = state.auth.user_count().await == 0;
            HtmlTemplate(RegisterTemplate {
                prefill_username: form.username.trim().to_string(),
                prefill_display_name: form.display_name.trim().to_string(),
                error_message: msg,
                requires_invite: state.auth.requires_invite_code(),
                is_first_user,
            })
            .into_response()
        }
    }
}

pub async fn logout(headers: HeaderMap) -> Response {
    let secure_attr = if is_https_request(&headers) {
        "; Secure"
    } else {
        ""
    };
    let clear_session =
        format!("{SESSION_COOKIE_NAME}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0{secure_attr}");
    let clear_user =
        format!("{USER_DISPLAY_COOKIE_NAME}=; SameSite=Lax; Path=/; Max-Age=0{secure_attr}");

    let mut resp = Redirect::to("/login").into_response();
    if let Ok(v) = HeaderValue::from_str(&clear_session) {
        resp.headers_mut().append(header::SET_COOKIE, v);
    }
    if let Ok(v) = HeaderValue::from_str(&clear_user) {
        resp.headers_mut().append(header::SET_COOKIE, v);
    }
    resp
}

pub async fn me(user: CurrentUser) -> impl IntoResponse {
    Json(serde_json::json!({
        "id": user.account.id,
        "username": user.account.username,
        "display_name": user.account.display_name
    }))
}

pub async fn health() -> impl IntoResponse {
    (StatusCode::OK, Json(serde_json::json!({ "status": "ok" })))
}
