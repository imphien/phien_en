use askama::Template;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};

use crate::domain::models::{
    CacheStats, Card, DashboardStats, Deck, DeckSummary, ReviewOverviewStats, ReviewWordItem,
};
use crate::domain::srs::IntervalPreview;
use crate::listening::ListeningLesson;
use crate::reading::ReadingPassage;
use crate::speaking::{SpeakingSession, SpeakingTopic};
use crate::writing::WritingLesson;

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
pub struct MaskedExample {
    pub before: String,
    pub mask: String,
    pub after: String,
}

#[derive(Debug, Clone)]
pub struct StudyCardView {
    pub card: Card,
    pub deck_name: String,
    pub preview: IntervalPreview,
    pub masked_example: MaskedExample,
    pub initial_mask: String,
}

#[derive(Template)]
#[template(path = "dashboard.html")]
pub struct DashboardTemplate {
    pub active_nav: &'static str,
    pub stats: DashboardStats,
    pub review_stats: ReviewOverviewStats,
    pub my_decks: Vec<DeckSummary>,
    pub library_decks: Vec<DeckSummary>,
    pub categories: Vec<String>,
    pub filter_q: String,
    pub filter_category: String,
    pub filter_level: String,
}

#[derive(Template)]
#[template(path = "partials/my_decks_section.html")]
pub struct MyDecksSectionPartial {
    pub my_decks: Vec<DeckSummary>,
}

#[derive(Template)]
#[template(path = "partials/library_deck_grid.html")]
pub struct LibraryDeckGridPartial {
    pub library_decks: Vec<DeckSummary>,
}

#[derive(Template)]
#[template(path = "partials/toggle_save_response.html")]
pub struct ToggleSaveResponsePartial {
    pub summary: DeckSummary,
    pub my_decks: Vec<DeckSummary>,
    pub from_my: bool,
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
    pub total_in_session: usize,
    pub total_cards_in_scope: usize,
    pub completed_runs: u32,
    pub seen_ids: String,
    pub current_card: Option<StudyCardView>,
    pub my_custom_decks: Vec<Deck>,
    pub last_feedback: String,
}

#[derive(Template)]
#[template(path = "partials/study_card.html")]
pub struct StudyCardPartial {
    pub deck_id_str: String,
    pub cram: bool,
    pub reviewed_count: usize,
    pub remaining_count: usize,
    pub total_in_session: usize,
    pub seen_ids: String,
    pub card: StudyCardView,
    pub my_custom_decks: Vec<Deck>,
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
    pub completed_runs: u32,
    pub last_feedback: String,
}

#[derive(Template)]
#[template(path = "partials/add_to_my_deck_result.html")]
pub struct AddToMyDeckResultPartial {
    pub message: String,
    pub added: bool,
}

#[derive(Template)]
#[template(path = "review.html")]
pub struct ReviewHubTemplate {
    pub active_nav: &'static str,
    pub stats: ReviewOverviewStats,
    pub words: Vec<ReviewWordItem>,
    pub active_filter: String,
}

#[derive(Template)]
#[template(path = "partials/review_word_list.html")]
pub struct ReviewWordListPartial {
    pub words: Vec<ReviewWordItem>,
    pub active_filter: String,
}

#[derive(Template)]
#[template(path = "cache_panel.html")]
pub struct CachePanelTemplate {
    pub active_nav: &'static str,
    pub stats: CacheStats,
    pub flash_message: String,
    pub flash_is_error: bool,
}

#[derive(Template)]
#[template(path = "listening_hub.html")]
pub struct ListeningHubTemplate {
    pub active_nav: &'static str,
    pub lessons: Vec<ListeningLesson>,
    pub filter_q: String,
    pub filter_level: String,
    pub error_message: String,
    pub prefill_url: String,
    pub prefill_title: String,
    pub show_manual_box: bool,
}

#[derive(Template)]
#[template(path = "listening_lesson.html")]
pub struct ListeningLessonTemplate {
    pub active_nav: &'static str,
    pub lesson: ListeningLesson,
    pub initial_mode: String,
    pub lesson_title_json: String,
    pub segments_json: String,
    pub completed_json: String,
    pub custom_decks_json: String,
    pub ai_configured: bool,
}

#[derive(Template)]
#[template(path = "speaking_hub.html")]
pub struct SpeakingHubTemplate {
    pub active_nav: &'static str,
    pub topics: Vec<SpeakingTopic>,
    pub sessions: Vec<SpeakingSession>,
}

#[derive(Template)]
#[template(path = "speaking_room.html")]
pub struct SpeakingRoomTemplate {
    pub active_nav: &'static str,
    pub session: SpeakingSession,
    pub messages_json: String,
}

#[derive(Template)]
#[template(path = "writing_hub.html")]
pub struct WritingHubTemplate {
    pub active_nav: &'static str,
    pub lessons: Vec<WritingLesson>,
    pub error_message: String,
    pub prefill_topic: String,
}

#[derive(Template)]
#[template(path = "writing_room.html")]
pub struct WritingRoomTemplate {
    pub active_nav: &'static str,
    pub lesson: WritingLesson,
    pub items_json: String,
}

#[derive(Template)]
#[template(path = "reading_hub.html")]
pub struct ReadingHubTemplate {
    pub active_nav: &'static str,
    pub passages: Vec<ReadingPassage>,
    pub filter_q: String,
    pub filter_level: String,
    pub error_message: String,
    pub prefill_topic: String,
    pub prefill_mode: String,
}

#[derive(Template)]
#[template(path = "reading_room.html")]
pub struct ReadingRoomTemplate {
    pub active_nav: &'static str,
    pub passage: ReadingPassage,
    pub passage_json: String,
    pub custom_decks_json: String,
}

#[derive(Template)]
#[template(path = "login.html")]
pub struct LoginTemplate {
    pub next: String,
    pub prefill_username: String,
    pub error_message: String,
    pub has_users: bool,
}

#[derive(Template)]
#[template(path = "register.html")]
pub struct RegisterTemplate {
    pub prefill_username: String,
    pub prefill_display_name: String,
    pub error_message: String,
    pub requires_invite: bool,
    pub is_first_user: bool,
}
