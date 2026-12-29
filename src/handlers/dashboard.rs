use axum::extract::{Form, Path, Query, State};
use axum::response::{IntoResponse, Redirect};
use chrono::Utc;
use serde::Deserialize;
use uuid::Uuid;

use crate::app::AppState;
use crate::auth::CurrentUser;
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
) -> impl IntoResponse {
    let now = Utc::now();
    let stats = state.repo.dashboard_stats(now);
    let review_stats = state.repo.review_overview_stats(now);
    let my_decks = state.repo.list_my_decks(now);
    let filter = DeckFilter {
        query: query.q.clone(),
        category: query.category.clone(),
        level: query.level.clone(),
    };
    let library_decks = state.repo.list_library_decks(&filter, now);
    let categories = state.repo.list_categories();

    HtmlTemplate(DashboardTemplate {
        active_nav: "dashboard",
        stats,
        review_stats,
        my_decks,
        library_decks,
        categories,
        filter_q: query.q,
        filter_category: query.category,
        filter_level: query.level.to_ascii_uppercase(),
    })
}

pub async fn filter_library_decks(
    state: CurrentUser,
    Query(query): Query<DeckFilterQuery>,
) -> impl IntoResponse {
    let now = Utc::now();
    let filter = DeckFilter {
        query: query.q,
        category: query.category,
        level: query.level,
    };
    let library_decks = state.repo.list_library_decks(&filter, now);

    HtmlTemplate(LibraryDeckGridPartial { library_decks })
}

pub async fn create_deck(
    state: CurrentUser,
    Form(form): Form<CreateDeckForm>,
) -> Result<impl IntoResponse, AppError> {
    state.repo.create_deck(CreateDeckInput {
        name: form.name,
        description: form.description,
        accent_color: form.accent_color,
        category: form.category,
        level: form.level,
    })?;

    let my_decks = state.repo.list_my_decks(Utc::now());
    Ok(HtmlTemplate(MyDecksSectionPartial { my_decks }))
}

pub async fn delete_deck(
    state: CurrentUser,
    Path(deck_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    state.repo.delete_deck(deck_id)?;
    let my_decks = state.repo.list_my_decks(Utc::now());
    Ok(HtmlTemplate(MyDecksSectionPartial { my_decks }))
}

pub async fn toggle_save_deck(
    state: CurrentUser,
    Path(deck_id): Path<Uuid>,
    Query(query): Query<ToggleSaveQuery>,
) -> Result<impl IntoResponse, AppError> {
    let now = Utc::now();
    let summary = state.repo.toggle_save_deck(deck_id, now)?;
    let my_decks = state.repo.list_my_decks(now);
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
    if let Err(err) = app.auth.seed_vocab_for_user(user.account.id).await {
        tracing::error!("Lỗi nạp lại thư viện từ vựng: {err}");
    }
    Redirect::to("/")
}
