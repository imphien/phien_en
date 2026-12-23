use askama::Template;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};

use crate::domain::models::{CacheStats, Card, DashboardStats, DeckSummary};
use crate::domain::srs::IntervalPreview;

pub struct HtmlTemplate<T>(pub T);

impl<T: Template> IntoResponse for HtmlTemplate<T> {
    fn into_response(self) -> Response {
        match self.0.render() {
            Ok(html) => Html(html).into_response(),
            Err(err) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Lỗi render template: {err}"),
            )
                .into_response(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct StudyCardView {
    pub card: Card,
    pub deck_name: String,
    pub preview: IntervalPreview,
}

#[derive(Template)]
#[template(path = "dashboard.html")]
pub struct DashboardTemplate {
    pub active_nav: &'static str,
    pub stats: DashboardStats,
    pub decks: Vec<DeckSummary>,
}

#[derive(Template)]
#[template(path = "partials/deck_card.html")]
pub struct DeckCardPartial {
    pub summary: DeckSummary,
}

#[derive(Template)]
#[template(path = "deck_detail.html")]
pub struct DeckDetailTemplate {
    pub active_nav: &'static str,
    pub summary: DeckSummary,
    pub cards: Vec<Card>,
    pub query: String,
    pub status_filter: String,
}

#[derive(Template)]
#[template(path = "partials/card_list.html")]
pub struct CardListPartial {
    pub cards: Vec<Card>,
}

#[derive(Template)]
#[template(path = "partials/card_row.html")]
pub struct CardRowPartial {
    pub card: Card,
}

#[derive(Template)]
#[template(path = "partials/card_edit_row.html")]
pub struct CardEditRowPartial {
    pub card: Card,
}

#[derive(Template)]
#[template(path = "study.html")]
pub struct StudyPageTemplate {
    pub active_nav: &'static str,
    pub deck_title: String,
    pub deck_id_str: String,
    pub cram: bool,
    pub reviewed_count: usize,
    pub remaining_count: usize,
    pub total_cards_in_scope: usize,
    pub seen_ids: String,
    pub current_card: Option<StudyCardView>,
    pub last_feedback: String,
}

#[derive(Template)]
#[template(path = "partials/study_card.html")]
pub struct StudyCardPartial {
    pub deck_id_str: String,
    pub cram: bool,
    pub reviewed_count: usize,
    pub remaining_count: usize,
    pub seen_ids: String,
    pub card: StudyCardView,
    pub last_feedback: String,
}

#[derive(Template)]
#[template(path = "partials/study_done.html")]
pub struct StudyDonePartial {
    pub deck_id_str: String,
    pub deck_title: String,
    pub cram: bool,
    pub reviewed_count: usize,
    pub total_cards_in_scope: usize,
    pub last_feedback: String,
}

#[derive(Template)]
#[template(path = "cache_panel.html")]
pub struct CachePanelTemplate {
    pub active_nav: &'static str,
    pub stats: CacheStats,
    pub flash_message: String,
    pub flash_is_error: bool,
}
