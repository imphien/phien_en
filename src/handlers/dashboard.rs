use axum::extract::{Form, Path, Query, State};
use axum::response::{IntoResponse, Redirect};
use chrono::Utc;
use serde::Deserialize;
use uuid::Uuid;

use crate::app::AppState;
use crate::auth::CurrentUser;
use crate::db::vocab;
use crate::domain::models::{CreateDeckInput, DeckFilter};
use crate::error::AppError;
use crate::templates::{
    DashboardTemplate, HtmlTemplate, LibraryDeckGridPartial, MyDecksSectionPartial,
    ToggleSaveResponsePartial,
};

#[derive(Debug, Default, Deserialize)]
pub struct DeckFilterQuery {
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub level: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateDeckForm {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub accent_color: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub level: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct ToggleSaveQuery {
    #[serde(default)]
    pub from: String,
}

pub async fn index(
    state: CurrentUser,
    Query(query): Query<DeckFilterQuery>,
) -> Result<impl IntoResponse, AppError> {
    let now = Utc::now();
    let uid = state.user_id();
    let stats = vocab::dashboard_stats(&state.pool, uid, now).await?;
    let review_stats = vocab::review_overview_stats(&state.pool, uid, now).await?;
    let my_decks = vocab::list_my_decks(&state.pool, uid, now).await?;
    let filter = DeckFilter {
        query: query.q.clone(),
        category: query.category.clone(),
        level: query.level.clone(),
    };
    let library_decks = vocab::list_library_decks(&state.pool, uid, &filter, now).await?;
    let categories = vocab::list_categories(&state.pool, uid).await?;

    Ok(HtmlTemplate(DashboardTemplate {
        active_nav: "dashboard",
        stats,
        review_stats,
        my_decks,
        library_decks,
        categories,
        filter_q: query.q,
        filter_category: query.category,
        filter_level: query.level.to_ascii_uppercase(),
    }))
}

pub async fn filter_library_decks(
    state: CurrentUser,
    Query(query): Query<DeckFilterQuery>,
) -> Result<impl IntoResponse, AppError> {
    let now = Utc::now();
    let filter = DeckFilter {
        query: query.q,
        category: query.category,
        level: query.level,
    };
    let library_decks = vocab::list_library_decks(&state.pool, state.user_id(), &filter, now).await?;

    Ok(HtmlTemplate(LibraryDeckGridPartial { library_decks }))
}

pub async fn create_deck(
    state: CurrentUser,
    Form(form): Form<CreateDeckForm>,
) -> Result<impl IntoResponse, AppError> {
    let uid = state.user_id();
    vocab::create_deck(
        &state.pool,
        uid,
        CreateDeckInput {
            name: form.name,
            description: form.description,
            accent_color: form.accent_color,
            category: form.category,
            level: form.level,
        },
    )
    .await?;

    let my_decks = vocab::list_my_decks(&state.pool, uid, Utc::now()).await?;
    Ok(HtmlTemplate(MyDecksSectionPartial { my_decks }))
}

pub async fn delete_deck(
    state: CurrentUser,
    Path(deck_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let uid = state.user_id();
    vocab::delete_deck(&state.pool, uid, deck_id).await?;
    let my_decks = vocab::list_my_decks(&state.pool, uid, Utc::now()).await?;
    Ok(HtmlTemplate(MyDecksSectionPartial { my_decks }))
}

pub async fn toggle_save_deck(
    state: CurrentUser,
    Path(deck_id): Path<Uuid>,
    Query(query): Query<ToggleSaveQuery>,
) -> Result<impl IntoResponse, AppError> {
    let now = Utc::now();
    let uid = state.user_id();
    let summary = vocab::toggle_save_deck(&state.pool, uid, deck_id, now).await?;
    let my_decks = vocab::list_my_decks(&state.pool, uid, now).await?;
    let from_my = query.from == "my";

    Ok(HtmlTemplate(ToggleSaveResponsePartial {
        summary,
        my_decks,
        from_my,
    }))
}

/// Synchronously seeds any missing curated library decks (32 decks · 1,390 words)
/// for the current user without touching their custom decks or SRS progress.
pub async fn seed_library_decks(
    State(app): State<AppState>,
    user: CurrentUser,
) -> impl IntoResponse {
    if let Err(err) = app.auth.seed_vocab_for_user(user.user_id()).await {
        tracing::error!("Lỗi nạp lại thư viện từ vựng: {err}");
    }
    Redirect::to("/")
}
