use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, Request};
use axum::http::{header, HeaderValue};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{delete, get, post};
use axum::Router;
use chrono::Utc;
use tower_http::services::ServeDir;
use tower_http::trace::TraceLayer;
use uuid::Uuid;

use crate::auth::{AuthManager, CurrentUser, UserAccount, UserStores};
use crate::cache::VocabRepository;
use crate::handlers::{
    auth, cache_ops, dashboard, deck, listening, reading, review, speaking, study, tts, writing,
};
use crate::listening::store::ListeningStore;
use crate::reading::store::ReadingStore;
use crate::speaking::store::SpeakingStore;
use crate::writing::store::WritingStore;

#[derive(Clone)]
pub struct AppState {
    pub auth: Arc<AuthManager>,
    /// Used ONLY in automated unit/integration tests via `build_app(repo)`.
    /// Always `None` in production (`build_app_multiuser`).
    pub test_default_user: Option<CurrentUser>,
}

/// Builds an in-memory single-user router for automated tests.
pub fn build_app(repo: Arc<dyn VocabRepository>) -> Router {
    let default_user = CurrentUser {
        account: UserAccount {
            id: Uuid::nil(),
            username: "test".to_string(),
            display_name: "Test User".to_string(),
            password_hash: String::new(),
            created_at: Utc::now(),
        },
        stores: Arc::new(UserStores {
            repo,
            listening: Arc::new(ListeningStore::in_memory()),
            speaking: Arc::new(SpeakingStore::in_memory()),
            writing: Arc::new(WritingStore::in_memory()),
            reading: Arc::new(ReadingStore::in_memory()),
        }),
    };

    build_router(AppState {
        auth: Arc::new(AuthManager::in_memory()),
        test_default_user: Some(default_user),
    })
}

/// Builds the full multi-user web application router backed by per-user JSON persistence.
pub fn build_app_multiuser(auth_manager: Arc<AuthManager>) -> Router {
    build_router(AppState {
        auth: auth_manager,
        test_default_user: None,
    })
}

fn build_router(state: AppState) -> Router {
    Router::new()
        // Health check & Auth (public)
        .route("/health", get(auth::health))
        .route("/login", get(auth::login_page).post(auth::login_submit))
        .route(
            "/register",
            get(auth::register_page).post(auth::register_submit),
        )
        .route("/logout", post(auth::logout))
        .route("/api/me", get(auth::me))
        // Dashboard & Decks
        .route("/", get(dashboard::index))
        .route("/decks", post(dashboard::create_deck))
        .route("/decks/seed", post(dashboard::seed_library_decks))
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
        // Writing (AI Sentence Translation & Grading)
        .route("/writing", get(writing::hub))
        .route("/writing/create", post(writing::create_lesson))
        .route(
            "/writing/{id}",
            get(writing::room).delete(writing::delete_lesson),
        )
        .route("/writing/{id}/check", post(writing::check_answer))
        .route("/writing/{id}/refresh", post(writing::refresh_lesson))
        // Reading (AI Topic Passage Generator & User Passage Analyzer)
        .route("/reading", get(reading::hub))
        .route("/reading/generate", post(reading::generate_from_topic))
        .route("/reading/from-text", post(reading::create_from_text))
        .route("/reading/vocab/lookup", post(reading::lookup_vocab))
        .route("/reading/vocab/save", post(reading::save_vocab_to_my_deck))
        .route(
            "/reading/{id}",
            get(reading::room).delete(reading::delete_passage),
        )
        .route("/reading/{id}/submit", post(reading::submit_answers))
        .route("/reading/{id}/reset", post(reading::reset_attempt))
        .route("/reading/{id}/explain", post(reading::explain_question))
        .route("/reading/{id}/translate", post(reading::translate_passage))
        // Clear MP3 TTS Audio
        .route("/api/tts", get(tts::synthesize))
        // In-Memory Cache Operations
        .route("/cache", get(cache_ops::cache_panel))
        .route("/cache/export", get(cache_ops::export_cache))
        .route("/cache/import", post(cache_ops::import_cache))
        .route("/cache/reset", post(cache_ops::reset_cache))
        // Static assets (CSS/JS)
        .nest_service("/static", ServeDir::new("static"))
        .layer(middleware::from_fn(no_cache_dynamic_pages))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// Prevents browser HTTP cache & Back-Forward Cache (bfcache) from serving stale HTML
/// when navigating back after creating, editing, or deleting items.
async fn no_cache_dynamic_pages(req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    let mut resp = next.run(req).await;
    if !path.starts_with("/static/") && !path.starts_with("/api/tts") {
        let headers = resp.headers_mut();
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store, no-cache, must-revalidate, private"),
        );
        headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    }
    resp
}
