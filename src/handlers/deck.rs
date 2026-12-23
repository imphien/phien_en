use axum::extract::{Form, Path, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use chrono::Utc;
use serde::Deserialize;
use uuid::Uuid;

use crate::app::AppState;
use crate::domain::models::{CardFilter, CardStatus, CreateCardInput, UpdateCardInput};
use crate::error::AppError;
use crate::templates::{
    CardEditRowPartial, CardListPartial, CardRowPartial, DeckDetailTemplate, HtmlTemplate,
};

#[derive(Debug, Default, Deserialize)]
pub struct CardFilterQuery {
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub status: String,
}

#[derive(Debug, Deserialize)]
pub struct CardForm {
    pub word: String,
    #[serde(default)]
    pub phonetic: String,
    #[serde(default)]
    pub part_of_speech: String,
    pub meaning: String,
    #[serde(default)]
    pub example: String,
    #[serde(default)]
    pub example_translation: String,
    #[serde(default)]
    pub notes: String,
}

pub async fn deck_detail(
    State(state): State<AppState>,
    Path(deck_id): Path<Uuid>,
    Query(query): Query<CardFilterQuery>,
) -> Result<impl IntoResponse, AppError> {
    let now = Utc::now();
    let summary = state.repo.get_deck_summary(deck_id, now)?;
    let filter = CardFilter {
        query: query.q.clone(),
        status: CardStatus::from_filter(&query.status),
    };
    let cards = state.repo.list_cards(deck_id, &filter)?;

    Ok(HtmlTemplate(DeckDetailTemplate {
        active_nav: "dashboard",
        summary,
        cards,
        query: query.q,
        status_filter: query.status,
    }))
}

pub async fn list_cards(
    State(state): State<AppState>,
    Path(deck_id): Path<Uuid>,
    Query(query): Query<CardFilterQuery>,
) -> Result<impl IntoResponse, AppError> {
    let filter = CardFilter {
        query: query.q,
        status: CardStatus::from_filter(&query.status),
    };
    let cards = state.repo.list_cards(deck_id, &filter)?;
    Ok(HtmlTemplate(CardListPartial { cards }))
}

pub async fn create_card(
    State(state): State<AppState>,
    Path(deck_id): Path<Uuid>,
    Form(form): Form<CardForm>,
) -> Result<impl IntoResponse, AppError> {
    let card = state.repo.create_card(CreateCardInput {
        deck_id,
        word: form.word,
        phonetic: form.phonetic,
        part_of_speech: form.part_of_speech,
        meaning: form.meaning,
        example: form.example,
        example_translation: form.example_translation,
        notes: form.notes,
    })?;

    Ok(HtmlTemplate(CardRowPartial { card }))
}

pub async fn get_card_row(
    State(state): State<AppState>,
    Path(card_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let card = state.repo.get_card(card_id)?;
    Ok(HtmlTemplate(CardRowPartial { card }))
}

pub async fn edit_card_form(
    State(state): State<AppState>,
    Path(card_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let card = state.repo.get_card(card_id)?;
    Ok(HtmlTemplate(CardEditRowPartial { card }))
}

pub async fn update_card(
    State(state): State<AppState>,
    Path(card_id): Path<Uuid>,
    Form(form): Form<CardForm>,
) -> Result<impl IntoResponse, AppError> {
    let card = state.repo.update_card(
        card_id,
        UpdateCardInput {
            word: form.word,
            phonetic: form.phonetic,
            part_of_speech: form.part_of_speech,
            meaning: form.meaning,
            example: form.example,
            example_translation: form.example_translation,
            notes: form.notes,
        },
    )?;

    Ok(HtmlTemplate(CardRowPartial { card }))
}

pub async fn delete_card(
    State(state): State<AppState>,
    Path(card_id): Path<Uuid>,
) -> Result<StatusCode, AppError> {
    state.repo.delete_card(card_id)?;
    Ok(StatusCode::OK)
}

pub async fn reset_card(
    State(state): State<AppState>,
    Path(card_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let card = state.repo.reset_card_progress(card_id, Utc::now())?;
    Ok(HtmlTemplate(CardRowPartial { card }))
}
