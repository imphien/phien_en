use std::sync::Arc;

use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, post};
use axum::Router;
use tower_http::services::ServeDir;
use tower_http::trace::TraceLayer;

use crate::cache::VocabRepository;
use crate::handlers::{cache_ops, dashboard, deck, listening, review, speaking, study, tts};
use crate::listening::store::ListeningStore;
use crate::speaking::store::SpeakingStore;

#[derive(Clone)]
pub struct AppState {
    pub repo: Arc<dyn VocabRepository>,
    pub listening: Arc<ListeningStore>,
    pub speaking: Arc<SpeakingStore>,
}

pub fn build_app(repo: Arc<dyn VocabRepository>) -> Router {
    build_app_full(
        repo,
        Arc::new(ListeningStore::in_memory()),
        Arc::new(SpeakingStore::in_memory()),
    )
}

pub fn build_app_full(
    repo: Arc<dyn VocabRepository>,
    listening_store: Arc<ListeningStore>,
    speaking_store: Arc<SpeakingStore>,
) -> Router {
    let state = AppState {
        repo,
        listening: listening_store,
        speaking: speaking_store,
    };

    Router::new()
        // Dashboard & Decks
        .route("/", get(dashboard::index))
        .route("/decks", post(dashboard::create_deck))
        .route("/decks/filter", get(dashboard::filter_library_decks))
        .route(
            "/decks/{id}",
            get(deck::deck_detail).delete(dashboard::delete_deck),
        )
        .route("/decks/{id}/save", post(dashboard::toggle_save_deck))
        // Deck Cards (HTMX search, inline add/edit/delete/reset)
        .route(
            "/decks/{id}/cards",
            get(deck::list_cards).post(deck::create_card),
        )
        .route(
            "/cards/{id}",
            get(deck::get_card_row)
                .put(deck::update_card)
                .delete(deck::delete_card),
        )
        .route("/cards/{id}/edit", get(deck::edit_card_form))
        .route("/cards/{id}/reset", post(deck::reset_card))
        // Review Hub ("Các từ cần ôn")
        .route("/review", get(review::review_hub))
        .route("/review/list", get(review::review_word_list))
        // SRS Study Sessions
        .route("/study", get(study::study_all))
        .route("/decks/{id}/study", get(study::study_deck))
        .route("/study/review", post(study::submit_review))
        .route(
            "/study/cards/{id}/add-to-my-deck",
            post(study::add_to_my_deck),
        )
        // Listening (YouTube Dictation + AI Shadowing)
        .route("/listening", get(listening::hub))
        .route("/listening/create", post(listening::create_lesson))
        .route(
            "/listening/shadowing/analyze",
            post(listening::analyze_shadowing).layer(DefaultBodyLimit::max(8 * 1024 * 1024)),
        )
        .route(
            "/listening/{id}",
            get(listening::lesson_view).delete(listening::delete_lesson),
        )
        .route(
            "/listening/{id}/segments/{idx}/complete",
            post(listening::mark_segment_complete),
        )
        .route("/listening/{id}/delete", delete(listening::delete_lesson))
        // Speaking (Bilingual AI Speaking Teacher)
        .route("/speaking", get(speaking::hub))
        .route("/speaking/start", post(speaking::start_session))
        .route(
            "/speaking/{id}",
            get(speaking::room).delete(speaking::delete_session),
        )
        .route(
            "/speaking/{id}/turn",
            post(speaking::send_turn).layer(DefaultBodyLimit::max(10 * 1024 * 1024)),
        )
        // Clear MP3 TTS Audio
        .route("/api/tts", get(tts::synthesize))
        // In-Memory Cache Operations
        .route("/cache", get(cache_ops::cache_panel))
        .route("/cache/export", get(cache_ops::export_cache))
        .route("/cache/import", post(cache_ops::import_cache))
        .route("/cache/reset", post(cache_ops::reset_cache))
        // Static assets (CSS/JS)
        .nest_service("/static", ServeDir::new("static"))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
