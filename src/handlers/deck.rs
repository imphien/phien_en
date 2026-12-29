use axum::extract::{Form, Path, Query};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use chrono::Utc;
use serde::Deserialize;
use uuid::Uuid;

use crate::auth::CurrentUser;
use crate::db::vocab;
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
    state: CurrentUser,
    Path(deck_id): Path<Uuid>,
    Query(query): Query<CardFilterQuery>,
) -> Result<impl IntoResponse, AppError> {
    let now = Utc::now();
    let uid = state.user_id();
    let summary = vocab::get_deck_summary(&state.pool, uid, deck_id, now).await?;
    let filter = CardFilter {
        query: query.q.clone(),
        status: CardStatus::from_filter(&query.status),
    };
    let cards = vocab::list_cards(&state.pool, uid, deck_id, &filter).await?;

    Ok(HtmlTemplate(DeckDetailTemplate {
        active_nav: "dashboard",
        summary,
        cards,
        query: query.q,
        status_filter: query.status,
    }))
}

pub async fn list_cards(
    state: CurrentUser,
    Path(deck_id): Path<Uuid>,
    Query(query): Query<CardFilterQuery>,
) -> Result<impl IntoResponse, AppError> {
    let filter = CardFilter {
        query: query.q,
        status: CardStatus::from_filter(&query.status),
    };
    let cards = vocab::list_cards(&state.pool, state.user_id(), deck_id, &filter).await?;
    Ok(HtmlTemplate(CardListPartial { cards }))
}

pub async fn create_card(
    state: CurrentUser,
    Path(deck_id): Path<Uuid>,
    Form(form): Form<CardForm>,
) -> Result<impl IntoResponse, AppError> {
    let card = vocab::create_card(
        &state.pool,
        state.user_id(),
        CreateCardInput {
            deck_id,
            word: form.word,
            phonetic: form.phonetic,
            part_of_speech: form.part_of_speech,
            meaning: form.meaning,
            example: form.example,
            example_translation: form.example_translation,
            notes: form.notes,
        },
    )
    .await?;

    Ok(HtmlTemplate(CardRowPartial { card }))
}

pub async fn get_card_row(
    state: CurrentUser,
    Path(card_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let card = vocab::get_card(&state.pool, state.user_id(), card_id).await?;
    Ok(HtmlTemplate(CardRowPartial { card }))
}

pub async fn edit_card_form(
    state: CurrentUser,
    Path(card_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let card = vocab::get_card(&state.pool, state.user_id(), card_id).await?;
    Ok(HtmlTemplate(CardEditRowPartial { card }))
}

pub async fn update_card(
    state: CurrentUser,
    Path(card_id): Path<Uuid>,
    Form(form): Form<CardForm>,
) -> Result<impl IntoResponse, AppError> {
    let card = vocab::update_card(
        &state.pool,
        state.user_id(),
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
    )
    .await?;

    Ok(HtmlTemplate(CardRowPartial { card }))
}

pub async fn delete_card(
    state: CurrentUser,
    Path(card_id): Path<Uuid>,
) -> Result<StatusCode, AppError> {
    vocab::delete_card(&state.pool, state.user_id(), card_id).await?;
    Ok(StatusCode::OK)
}

pub async fn reset_card(
    state: CurrentUser,
    Path(card_id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let card = vocab::reset_card_progress(&state.pool, state.user_id(), card_id, Utc::now()).await?;
    Ok(HtmlTemplate(CardRowPartial { card }))
}
