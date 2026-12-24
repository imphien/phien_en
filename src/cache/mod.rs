pub mod memory;
pub mod seed;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domain::models::{
    CacheSnapshot, CacheStats, Card, CardFilter, CreateCardInput, CreateDeckInput, DashboardStats,
    Deck, DeckFilter, DeckSummary, ReviewLog, ReviewOverviewStats, ReviewRating, ReviewWordItem,
    UpdateCardInput,
};
use crate::error::AppError;

/// Storage abstraction so the app runs 100% on In-Memory Cache today
/// and can later adopt SQLite/PostgreSQL without touching handlers or SRS logic.
pub trait VocabRepository: Send + Sync {
    fn list_deck_summaries(&self, now: DateTime<Utc>) -> Vec<DeckSummary>;
    fn list_my_decks(&self, now: DateTime<Utc>) -> Vec<DeckSummary>;
    fn list_custom_decks(&self) -> Vec<Deck>;
    fn list_library_decks(&self, filter: &DeckFilter, now: DateTime<Utc>) -> Vec<DeckSummary>;
    fn list_categories(&self) -> Vec<String>;
    fn toggle_save_deck(&self, deck_id: Uuid, now: DateTime<Utc>) -> Result<DeckSummary, AppError>;
    fn increment_deck_completed_runs(&self, deck_id: Uuid) -> Result<u32, AppError>;
    fn add_card_to_my_deck(
        &self,
        card_id: Uuid,
        target_deck_id: Option<Uuid>,
    ) -> Result<(Deck, bool), AppError>;
    fn get_deck(&self, deck_id: Uuid) -> Result<Deck, AppError>;
    fn get_deck_summary(&self, deck_id: Uuid, now: DateTime<Utc>) -> Result<DeckSummary, AppError>;
    fn create_deck(&self, input: CreateDeckInput) -> Result<DeckSummary, AppError>;
    fn delete_deck(&self, deck_id: Uuid) -> Result<(), AppError>;

    fn list_cards(&self, deck_id: Uuid, filter: &CardFilter) -> Result<Vec<Card>, AppError>;
    fn get_card(&self, card_id: Uuid) -> Result<Card, AppError>;
    fn create_card(&self, input: CreateCardInput) -> Result<Card, AppError>;
    fn update_card(&self, card_id: Uuid, input: UpdateCardInput) -> Result<Card, AppError>;
    fn delete_card(&self, card_id: Uuid) -> Result<(), AppError>;
    fn reset_card_progress(&self, card_id: Uuid, now: DateTime<Utc>) -> Result<Card, AppError>;

    fn study_queue(
        &self,
        deck_id: Option<Uuid>,
        cram: bool,
        exclude_ids: &[Uuid],
        now: DateTime<Utc>,
    ) -> Vec<Card>;
    fn submit_review(
        &self,
        card_id: Uuid,
        rating: ReviewRating,
        now: DateTime<Utc>,
    ) -> Result<(Card, ReviewLog), AppError>;
    fn mark_card_mastered(
        &self,
        card_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<(Card, ReviewLog), AppError>;

    fn dashboard_stats(&self, now: DateTime<Utc>) -> DashboardStats;
    fn review_overview_stats(&self, now: DateTime<Utc>) -> ReviewOverviewStats;
    fn list_review_words(&self, filter: &str, now: DateTime<Utc>) -> Vec<ReviewWordItem>;
    fn cache_stats(&self) -> CacheStats;
    fn export_snapshot(&self) -> CacheSnapshot;
    fn import_snapshot(&self, snapshot: CacheSnapshot) -> Result<CacheStats, AppError>;
    fn reset_to_seed(&self) -> CacheStats;
}
