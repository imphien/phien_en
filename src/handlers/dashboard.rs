use axum::extract::{Form, Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use chrono::Utc;
use serde::Deserialize;
use uuid::Uuid;

use crate::app::AppState;
use crate::domain::models::CreateDeckInput;
use crate::error::AppError;
use crate::templates::{DashboardTemplate, DeckCardPartial, HtmlTemplate};

#[derive(Debug, Deserialize)]
pub struct CreateDeckForm {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub accent_color: String,
}

pub async fn index(State(state): State<AppState>) -> impl IntoResponse {
    let now = Utc::now();
    let stats = state.repo.dashboard_stats(now);
    let decks = state.repo.list_deck_summaries(now);

    HtmlTemplate(DashboardTemplate {
        active_nav: "dashboard",
        stats,
        decks,
    })
}

pub async fn create_deck(
    State(state): State<AppState>,
    Form(form): Form<CreateDeckForm>,
) -> Result<impl IntoResponse, AppError> {
    let summary = state.repo.create_deck(CreateDeckInput {
        name: form.name,
        description: form.description,
        accent_color: form.accent_color,
    })?;

    Ok(HtmlTemplate(DeckCardPartial { summary }))
}

pub async fn delete_deck(
    State(state): State<AppState>,
    Path(deck_id): Path<Uuid>,
) -> Result<StatusCode, AppError> {
    state.repo.delete_deck(deck_id)?;
    Ok(StatusCode::OK)
}
