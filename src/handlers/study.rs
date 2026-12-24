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

fn total_cards_in_scope(state: &AppState, deck_id: Option<Uuid>) -> usize {
    let now = Utc::now();
    match deck_id {
        Some(id) => state
            .repo
            .get_deck_summary(id, now)
            .map(|s| s.total_cards)
            .unwrap_or(0),
        None => {
            let stats = state.repo.review_overview_stats(now);
            stats.due_now + stats.upcoming_review
        }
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
    state.repo.get_deck(deck_id)?;
    render_study_page(&state, Some(deck_id), is_cram_enabled(&query.cram))
}

fn render_study_page(
    state: &AppState,
    deck_id: Option<Uuid>,
    cram: bool,
) -> Result<HtmlTemplate<StudyPageTemplate>, AppError> {
    let now = Utc::now();
    let (active_nav, deck_title) = match deck_id {
        Some(id) => ("dashboard", state.repo.get_deck(id)?.name),
        None => ("dashboard", "Các từ cần ôn".to_string()),
    };

    let queue = state.repo.study_queue(deck_id, cram, &[], now);
    let remaining_count = queue.len();
    let total_in_session = remaining_count;
    let current_card = queue
        .into_iter()
        .next()
        .map(|card| build_study_view(state, card, now));
    let my_custom_decks = state.repo.list_custom_decks();

    Ok(HtmlTemplate(StudyPageTemplate {
        active_nav,
        deck_title,
        deck_id_str: deck_id.map(|id| id.to_string()).unwrap_or_default(),
        cram,
        reviewed_count: 0,
        remaining_count,
        total_in_session,
        total_cards_in_scope: total_cards_in_scope(state, deck_id),
        completed_runs: 0,
        seen_ids: String::new(),
        current_card,
        my_custom_decks,
        last_feedback: String::new(),
    }))
}

pub async fn submit_review(
    State(state): State<AppState>,
    Form(form): Form<SubmitReviewForm>,
) -> Result<Response, AppError> {
    let now = Utc::now();
    let rating_raw = form.rating.trim().to_ascii_lowercase();

    let last_feedback = if rating_raw == "master" || rating_raw == "mastered" {
        let (card, _) = state.repo.mark_card_mastered(form.card_id, now)?;
        format!("Đã đánh dấu '{}' là thành thạo.", card.word)
    } else {
        let rating = ReviewRating::parse(&rating_raw)
            .ok_or_else(|| AppError::BadRequest("Mức đánh giá không hợp lệ.".to_string()))?;
        let (card, _) = state.repo.submit_review(form.card_id, rating, now)?;
        match rating {
            ReviewRating::Again => format!(
                "Đã lưu '{}' — sẽ xuất hiện trong Các từ cần ôn sau 1 phút.",
                card.word
            ),
            ReviewRating::Hard => format!(
                "Đã lưu '{}' — sẽ xuất hiện trong Các từ cần ôn ({}).",
                card.word,
                card.srs.due_label(now)
            ),
            ReviewRating::Good => format!(
                "Tuyệt vời! '{}' sẽ quay lại sau {} ngày.",
                card.word, card.srs.interval_days
            ),
            ReviewRating::Easy => format!(
                "Rất nhanh! '{}' sẽ quay lại sau {} ngày.",
                card.word, card.srs.interval_days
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

    // Both deck passes and review sessions walk cleanly through every card once without infinite loops.
    let queue = state.repo.study_queue(deck_id, form.cram, &seen, now);
    let remaining_count = queue.len();
    let reviewed_count = form.reviewed_count + 1;
    let total_in_session = reviewed_count + remaining_count;

    if let Some(next_card) = queue.into_iter().next() {
        let card_view = build_study_view(&state, next_card, now);
        let my_custom_decks = state.repo.list_custom_decks();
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
                let runs = state.repo.increment_deck_completed_runs(id).unwrap_or(1);
                let title = state
                    .repo
                    .get_deck(id)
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
            total_cards_in_scope: total_cards_in_scope(&state, deck_id),
            completed_runs,
            last_feedback,
        })
        .into_response())
    }
}

pub async fn add_to_my_deck(
    State(state): State<AppState>,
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

    let (deck, added) = state.repo.add_card_to_my_deck(card_id, target_id)?;
    let message = if added {
        format!("Đã thêm vào '{}'", deck.name)
    } else {
        format!("Từ này đã có trong '{}'", deck.name)
    };

    Ok(HtmlTemplate(AddToMyDeckResultPartial { message, added }))
}
