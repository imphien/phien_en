use axum::extract::{Form, Path, Query, State};
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use serde::Deserialize;
use uuid::Uuid;

use crate::app::AppState;
use crate::domain::models::ReviewRating;
use crate::domain::srs::preview_intervals;
use crate::error::AppError;
use crate::templates::{
    HtmlTemplate, StudyCardPartial, StudyCardView, StudyDonePartial, StudyPageTemplate,
};

#[derive(Debug, Default, Deserialize)]
pub struct StudyQuery {
    #[serde(default)]
    pub cram: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SubmitReviewForm {
    pub card_id: Uuid,
    pub rating: String,
    #[serde(default)]
    pub deck_id: String,
    #[serde(default)]
    pub cram: bool,
    #[serde(default)]
    pub reviewed_count: usize,
    #[serde(default)]
    pub seen_ids: String,
}

fn is_cram_enabled(flag: &Option<String>) -> bool {
    matches!(
        flag.as_deref(),
        Some("1") | Some("true") | Some("yes") | Some("on")
    )
}

fn parse_seen_ids(raw: &str) -> Vec<Uuid> {
    raw.split(',')
        .filter(|s| !s.trim().is_empty())
        .filter_map(|s| Uuid::parse_str(s.trim()).ok())
        .collect()
}

fn format_seen_ids(ids: &[Uuid]) -> String {
    ids.iter()
        .map(Uuid::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

fn build_study_view(
    state: &AppState,
    card: crate::domain::models::Card,
    now: chrono::DateTime<Utc>,
) -> StudyCardView {
    let deck_name = state
        .repo
        .get_deck(card.deck_id)
        .map(|d| d.name)
        .unwrap_or_else(|_| "Từ vựng".to_string());
    let preview = preview_intervals(&card.srs, now);
    StudyCardView {
        card,
        deck_name,
        preview,
    }
}

fn total_cards_in_scope(state: &AppState, deck_id: Option<Uuid>) -> usize {
    let now = Utc::now();
    match deck_id {
        Some(id) => state
            .repo
            .get_deck_summary(id, now)
            .map(|s| s.total_cards)
            .unwrap_or(0),
        None => state.repo.dashboard_stats(now).total_cards,
    }
}

pub async fn study_all(
    State(state): State<AppState>,
    Query(query): Query<StudyQuery>,
) -> Result<impl IntoResponse, AppError> {
    render_study_page(&state, None, is_cram_enabled(&query.cram))
}

pub async fn study_deck(
    State(state): State<AppState>,
    Path(deck_id): Path<Uuid>,
    Query(query): Query<StudyQuery>,
) -> Result<impl IntoResponse, AppError> {
    // Validate deck exists
    state.repo.get_deck(deck_id)?;
    render_study_page(&state, Some(deck_id), is_cram_enabled(&query.cram))
}

fn render_study_page(
    state: &AppState,
    deck_id: Option<Uuid>,
    cram: bool,
) -> Result<HtmlTemplate<StudyPageTemplate>, AppError> {
    let now = Utc::now();
    let deck_title = match deck_id {
        Some(id) => state.repo.get_deck(id)?.name,
        None => "Tất cả bộ từ".to_string(),
    };

    let queue = state.repo.study_queue(deck_id, cram, &[], now);
    let remaining_count = queue.len();
    let current_card = queue
        .into_iter()
        .next()
        .map(|card| build_study_view(state, card, now));

    Ok(HtmlTemplate(StudyPageTemplate {
        active_nav: "study",
        deck_title,
        deck_id_str: deck_id.map(|id| id.to_string()).unwrap_or_default(),
        cram,
        reviewed_count: 0,
        remaining_count,
        total_cards_in_scope: total_cards_in_scope(state, deck_id),
        seen_ids: String::new(),
        current_card,
        last_feedback: String::new(),
    }))
}

pub async fn submit_review(
    State(state): State<AppState>,
    Form(form): Form<SubmitReviewForm>,
) -> Result<Response, AppError> {
    let rating = ReviewRating::parse(&form.rating)
        .ok_or_else(|| AppError::BadRequest("Mức đánh giá không hợp lệ.".to_string()))?;

    let now = Utc::now();
    let (updated_card, _) = state.repo.submit_review(form.card_id, rating, now)?;

    let deck_id = if form.deck_id.trim().is_empty() {
        None
    } else {
        Some(
            Uuid::parse_str(form.deck_id.trim())
                .map_err(|_| AppError::BadRequest("Deck ID không hợp lệ.".to_string()))?,
        )
    };

    let mut seen = parse_seen_ids(&form.seen_ids);
    if !seen.contains(&form.card_id) {
        seen.push(form.card_id);
    }

    // In normal SRS mode, pass only the just-reviewed card to avoid immediate back-to-back repeat if others exist.
    // In cram mode, exclude all seen cards so the user walks through each card once.
    let exclude_slice: Vec<Uuid> = if form.cram {
        seen.clone()
    } else {
        vec![form.card_id]
    };

    let queue = state.repo.study_queue(deck_id, form.cram, &exclude_slice, now);
    let remaining_count = queue.len();
    let reviewed_count = form.reviewed_count + 1;

    let last_feedback = match rating {
        ReviewRating::Again => format!(
            "Đã đánh dấu '{}' để ôn lại ngay trong phiên này.",
            updated_card.word
        ),
        ReviewRating::Hard => format!(
            "Đã lưu '{}' — hẹn gặp lại ({}).",
            updated_card.word,
            updated_card.srs.due_label(now)
        ),
        ReviewRating::Good => format!(
            "Tuyệt vời! '{}' sẽ quay lại sau {} ngày.",
            updated_card.word, updated_card.srs.interval_days
        ),
        ReviewRating::Easy => format!(
            "Rất nhanh! '{}' được đẩy lịch ôn sang {} ngày nữa.",
            updated_card.word, updated_card.srs.interval_days
        ),
    };

    if let Some(next_card) = queue.into_iter().next() {
        let card_view = build_study_view(&state, next_card, now);
        Ok(HtmlTemplate(StudyCardPartial {
            deck_id_str: form.deck_id,
            cram: form.cram,
            reviewed_count,
            remaining_count,
            seen_ids: format_seen_ids(&seen),
            card: card_view,
            last_feedback,
        })
        .into_response())
    } else {
        let deck_title = match deck_id {
            Some(id) => state
                .repo
                .get_deck(id)
                .map(|d| d.name)
                .unwrap_or_else(|_| "Bộ từ".to_string()),
            None => "Tất cả bộ từ".to_string(),
        };
        Ok(HtmlTemplate(StudyDonePartial {
            deck_id_str: form.deck_id,
            deck_title,
            cram: form.cram,
            reviewed_count,
            total_cards_in_scope: total_cards_in_scope(&state, deck_id),
            last_feedback,
        })
        .into_response())
    }
}
