use std::sync::Arc;

use axum::routing::{get, post};
use axum::Router;
use tower_http::services::ServeDir;
use tower_http::trace::TraceLayer;

use crate::cache::VocabRepository;
use crate::handlers::{cache_ops, dashboard, deck, study};

#[derive(Clone)]
pub struct AppState {
    pub repo: Arc<dyn VocabRepository>,
}

pub fn build_app(repo: Arc<dyn VocabRepository>) -> Router {
    let state = AppState { repo };

    Router::new()
        // Dashboard & Decks
        .route("/", get(dashboard::index))
        .route("/decks", post(dashboard::create_deck))
        .route("/decks/{id}", get(deck::deck_detail).delete(dashboard::delete_deck))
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
        // SRS Study Sessions
        .route("/study", get(study::study_all))
        .route("/decks/{id}/study", get(study::study_deck))
        .route("/study/review", post(study::submit_review))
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
