use axum::extract::{Query, State};
use axum::response::IntoResponse;
use chrono::Utc;
use serde::Deserialize;

use crate::app::AppState;
use crate::templates::{HtmlTemplate, ReviewHubTemplate, ReviewWordListPartial};

#[derive(Debug, Default, Deserialize)]
pub struct ReviewFilterQuery {
    #[serde(default)]
    pub filter: String,
}

fn normalize_filter(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "due" => "due".to_string(),
        "upcoming" => "upcoming".to_string(),
        "learning" => "learning".to_string(),
        "review" => "review".to_string(),
        "mastered" => "mastered".to_string(),
        "all_studied" => "all_studied".to_string(),
        _ => "pending".to_string(),
    }
}

pub async fn review_hub(
    State(state): State<AppState>,
    Query(query): Query<ReviewFilterQuery>,
) -> impl IntoResponse {
    let now = Utc::now();
    let stats = state.repo.review_overview_stats(now);
    let active_filter = normalize_filter(&query.filter);
    let words = state.repo.list_review_words(&active_filter, now);

    HtmlTemplate(ReviewHubTemplate {
        active_nav: "review",
        stats,
        words,
        active_filter,
    })
}

pub async fn review_word_list(
    State(state): State<AppState>,
    Query(query): Query<ReviewFilterQuery>,
) -> impl IntoResponse {
    let now = Utc::now();
    let active_filter = normalize_filter(&query.filter);
    let words = state.repo.list_review_words(&active_filter, now);

    HtmlTemplate(ReviewWordListPartial {
        words,
        active_filter,
    })
}
