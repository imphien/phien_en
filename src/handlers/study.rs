use axum::extract::{Form, Path, Query};
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use serde::Deserialize;
use uuid::Uuid;

use crate::auth::CurrentUser;
use crate::db::vocab;
use crate::domain::models::ReviewRating;
use crate::domain::srs::preview_intervals;
use crate::error::AppError;
use crate::templates::{
    AddToMyDeckResultPartial, HtmlTemplate, MaskedExample, StudyCardPartial, StudyCardView,
    StudyDonePartial, StudyPageTemplate,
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

#[derive(Debug, Default, Deserialize)]
pub struct AddToMyDeckForm {
    #[serde(default)]
    pub target_deck_id: String,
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

fn build_initial_mask(word: &str) -> String {
    word.chars()
        .map(|ch| if ch.is_alphanumeric() { '*' } else { ch })
        .collect()
}

fn mask_word_in_example(example: &str, word: &str) -> MaskedExample {
    let target = word.trim().to_ascii_lowercase();
    if example.is_empty() || target.is_empty() {
        return MaskedExample {
            before: example.to_string(),
            mask: String::new(),
            after: String::new(),
        };
    }

    let lower_example = example.to_ascii_lowercase();
    let mut candidates = vec![target.clone()];

    if !target.contains(' ') {
        candidates.push(format!("{target}s"));
        candidates.push(format!("{target}es"));
        candidates.push(format!("{target}ed"));
        candidates.push(format!("{target}d"));
        candidates.push(format!("{target}ing"));
        if target.len() > 3 && target.ends_with('e') {
            let stem = &target[..target.len() - 1];
            candidates.push(format!("{stem}ing"));
            candidates.push(format!("{stem}ed"));
        }
        if target.len() > 3 && target.ends_with('y') {
            let stem = &target[..target.len() - 1];
            candidates.push(format!("{stem}ies"));
            candidates.push(format!("{stem}ied"));
        }
    }

    candidates.sort_by(|a, b| b.len().cmp(&a.len()));
    candidates.dedup();

    for cand in &candidates {
        let mut search_from = 0;
        while let Some(rel) = lower_example[search_from..].find(cand.as_str()) {
            let start = search_from + rel;
            let end = start + cand.len();

            let before_ok = start == 0
                || !lower_example[..start]
                    .chars()
                    .next_back()
                    .map_or(false, |c| c.is_alphanumeric());
            let after_ok = end == lower_example.len()
                || !lower_example[end..]
                    .chars()
                    .next()
                    .map_or(false, |c| c.is_alphanumeric());

            if before_ok
                && after_ok
                && example.is_char_boundary(start)
                && example.is_char_boundary(end)
            {
                let matched = &example[start..end];
                return MaskedExample {
                    before: example[..start].to_string(),
                    mask: build_initial_mask(matched),
                    after: example[end..].to_string(),
                };
            }
            search_from = start + 1;
            while search_from < lower_example.len() && !lower_example.is_char_boundary(search_from) {
                search_from += 1;
            }
        }
    }

    MaskedExample {
        before: example.to_string(),
        mask: String::new(),
        after: String::new(),
    }
}

async fn build_study_view(
    state: &CurrentUser,
    card: crate::domain::models::Card,
    now: chrono::DateTime<Utc>,
) -> StudyCardView {
    let deck_name = vocab::get_deck(&state.pool, state.user_id(), card.deck_id)
        .await
        .map(|d| d.name)
        .unwrap_or_else(|_| "Từ vựng".to_string());
    let preview = preview_intervals(&card.srs, now);
    let masked_example = mask_word_in_example(&card.example, &card.word);
    let initial_mask = build_initial_mask(&card.word);
    StudyCardView {
        card,
        deck_name,
        preview,
        masked_example,
        initial_mask,
    }
}

async fn total_cards_in_scope(state: &CurrentUser, deck_id: Option<Uuid>) -> usize {
    let now = Utc::now();
    let uid = state.user_id();
    match deck_id {
        Some(id) => vocab::get_deck_summary(&state.pool, uid, id, now)
            .await
            .map(|s| s.total_cards)
            .unwrap_or(0),
        None => vocab::review_overview_stats(&state.pool, uid, now)
            .await
            .map(|stats| stats.due_now + stats.upcoming_review)
            .unwrap_or(0),
    }
}

pub async fn study_all(
    state: CurrentUser,
    Query(query): Query<StudyQuery>,
) -> Result<impl IntoResponse, AppError> {
    render_study_page(&state, None, is_cram_enabled(&query.cram)).await
}

pub async fn study_deck(
    state: CurrentUser,
    Path(deck_id): Path<Uuid>,
    Query(query): Query<StudyQuery>,
) -> Result<impl IntoResponse, AppError> {
    vocab::get_deck(&state.pool, state.user_id(), deck_id).await?;
    render_study_page(&state, Some(deck_id), is_cram_enabled(&query.cram)).await
}

async fn render_study_page(
    state: &CurrentUser,
    deck_id: Option<Uuid>,
    cram: bool,
) -> Result<HtmlTemplate<StudyPageTemplate>, AppError> {
    let now = Utc::now();
    let uid = state.user_id();
    let (active_nav, deck_title) = match deck_id {
        Some(id) => ("dashboard", vocab::get_deck(&state.pool, uid, id).await?.name),
        None => ("dashboard", "Các từ cần ôn".to_string()),
    };

    let queue = vocab::study_queue(&state.pool, uid, deck_id, cram, &[], now).await?;
    let remaining_count = queue.len();
    let total_in_session = remaining_count;
    let current_card = match queue.into_iter().next() {
        Some(card) => Some(build_study_view(state, card, now).await),
        None => None,
    };
    let my_custom_decks = vocab::list_custom_decks(&state.pool, uid).await?;

    Ok(HtmlTemplate(StudyPageTemplate {
        active_nav,
        deck_title,
        deck_id_str: deck_id.map(|id| id.to_string()).unwrap_or_default(),
        cram,
        reviewed_count: 0,
        remaining_count,
        total_in_session,
        total_cards_in_scope: total_cards_in_scope(state, deck_id).await,
        completed_runs: 0,
        seen_ids: String::new(),
        current_card,
        my_custom_decks,
        last_feedback: String::new(),
    }))
}

pub async fn submit_review(
    state: CurrentUser,
    Form(form): Form<SubmitReviewForm>,
) -> Result<Response, AppError> {
    let now = Utc::now();
    let uid = state.user_id();
    let rating_raw = form.rating.trim().to_ascii_lowercase();

    let last_feedback = if rating_raw == "master" || rating_raw == "mastered" {
        let (card, _) = vocab::mark_card_mastered(&state.pool, uid, form.card_id, now).await?;
        format!("Đã đánh dấu '{}' là thành thạo.", card.word)
    } else {
        let rating = ReviewRating::parse(&rating_raw)
            .ok_or_else(|| AppError::BadRequest("Mức đánh giá không hợp lệ.".to_string()))?;
        let (card, _) = vocab::submit_review(&state.pool, uid, form.card_id, rating, now).await?;
        match rating {
            ReviewRating::Again => format!(
                "Đã lưu '{}' — sẽ xuất hiện trong Các từ cần ôn sau 1 phút.",
                card.word
            ),
            ReviewRating::Hard => format!(
                "Đã lưu '{}' — sẽ xuất hiện trong Các từ cần ôn sau 1 giờ.",
                card.word
            ),
            ReviewRating::Good => format!(
                "Đã lưu '{}' — sẽ xuất hiện trong Các từ cần ôn sau 3 giờ.",
                card.word
            ),
            ReviewRating::Easy => format!(
                "Đã lưu '{}' — sẽ xuất hiện trong Các từ cần ôn sau 12 giờ.",
                card.word
            ),
        }
    };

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

    let queue = vocab::study_queue(&state.pool, uid, deck_id, form.cram, &seen, now).await?;
    let remaining_count = queue.len();
    let reviewed_count = form.reviewed_count + 1;
    let total_in_session = reviewed_count + remaining_count;

    if let Some(next_card) = queue.into_iter().next() {
        let card_view = build_study_view(&state, next_card, now).await;
        let my_custom_decks = vocab::list_custom_decks(&state.pool, uid).await?;
        Ok(HtmlTemplate(StudyCardPartial {
            deck_id_str: form.deck_id,
            cram: form.cram,
            reviewed_count,
            remaining_count,
            total_in_session,
            seen_ids: format_seen_ids(&seen),
            card: card_view,
            my_custom_decks,
            last_feedback,
        })
        .into_response())
    } else {
        let (deck_title, completed_runs) = match deck_id {
            Some(id) => {
                let runs = vocab::increment_deck_completed_runs(&state.pool, uid, id)
                    .await
                    .unwrap_or(1);
                let title = vocab::get_deck(&state.pool, uid, id)
                    .await
                    .map(|d| d.name)
                    .unwrap_or_else(|_| "Bộ thẻ".to_string());
                (title, runs)
            }
            None => ("Các từ cần ôn".to_string(), 0),
        };
        Ok(HtmlTemplate(StudyDonePartial {
            deck_id_str: form.deck_id,
            deck_title,
            cram: form.cram,
            reviewed_count,
            total_cards_in_scope: total_cards_in_scope(&state, deck_id).await,
            completed_runs,
            last_feedback,
        })
        .into_response())
    }
}

pub async fn add_to_my_deck(
    state: CurrentUser,
    Path(card_id): Path<Uuid>,
    Form(form): Form<AddToMyDeckForm>,
) -> Result<impl IntoResponse, AppError> {
    let target_id = if form.target_deck_id.trim().is_empty() {
        None
    } else {
        Some(
            Uuid::parse_str(form.target_deck_id.trim())
                .map_err(|_| AppError::BadRequest("Bộ thẻ đích không hợp lệ.".to_string()))?,
        )
    };

    let (deck, added) = vocab::add_card_to_my_deck(&state.pool, state.user_id(), card_id, target_id).await?;
    let message = if added {
        format!("Đã thêm vào '{}'", deck.name)
    } else {
        format!("Từ này đã có trong '{}'", deck.name)
    };

    Ok(HtmlTemplate(AddToMyDeckResultPartial { message, added }))
}
