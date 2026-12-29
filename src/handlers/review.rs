use axum::extract::Query;
use axum::response::IntoResponse;
use chrono::Utc;
use serde::Deserialize;

use crate::auth::CurrentUser;
use crate::db::vocab;
use crate::error::AppError;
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
    state: CurrentUser,
    Query(query): Query<ReviewFilterQuery>,
) -> Result<impl IntoResponse, AppError> {
    let now = Utc::now();
    let uid = state.user_id();
    let stats = vocab::review_overview_stats(&state.pool, uid, now).await?;
    let active_filter = normalize_filter(&query.filter);
    let words = vocab::list_review_words(&state.pool, uid, &active_filter, now).await?;

    Ok(HtmlTemplate(ReviewHubTemplate {
        active_nav: "review",
        stats,
        words,
        active_filter,
    }))
}

pub async fn review_word_list(
    state: CurrentUser,
    Query(query): Query<ReviewFilterQuery>,
) -> Result<impl IntoResponse, AppError> {
    let now = Utc::now();
    let active_filter = normalize_filter(&query.filter);
    let words = vocab::list_review_words(&state.pool, state.user_id(), &active_filter, now).await?;

    Ok(HtmlTemplate(ReviewWordListPartial {
        words,
        active_filter,
    }))
}
