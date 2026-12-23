use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};

use chrono::{DateTime, Duration, NaiveDate, Utc};
use uuid::Uuid;

use crate::cache::seed::build_seed_data;
use crate::cache::VocabRepository;
use crate::domain::models::{
    CacheSnapshot, CacheStats, Card, CardFilter, CardStatus, CreateCardInput, CreateDeckInput,
    DashboardStats, Deck, DeckSummary, ReviewLog, ReviewRating, SrsState, UpdateCardInput,
};
use crate::domain::srs::apply_review;
use crate::error::AppError;

#[derive(Debug, Default)]
struct CacheState {
    decks: HashMap<Uuid, Deck>,
    cards: HashMap<Uuid, Card>,
    review_logs: Vec<ReviewLog>,
}

#[derive(Debug, Clone)]
pub struct InMemoryCache {
    state: Arc<RwLock<CacheState>>,
    started_at: DateTime<Utc>,
}

impl InMemoryCache {
    pub fn new_empty() -> Self {
        Self {
            state: Arc::new(RwLock::new(CacheState::default())),
            started_at: Utc::now(),
        }
    }

    pub fn with_seed_data() -> Self {
        let now = Utc::now();
        let seed = build_seed_data(now);
        let mut state = CacheState::default();
        for deck in seed.decks {
            state.decks.insert(deck.id, deck);
        }
        for card in seed.cards {
            state.cards.insert(card.id, card);
        }
        Self {
            state: Arc::new(RwLock::new(state)),
            started_at: now,
        }
    }

    fn build_deck_summary(deck: &Deck, cards: &HashMap<Uuid, Card>, now: DateTime<Utc>) -> DeckSummary {
        let mut total_cards = 0usize;
        let mut due_cards = 0usize;
        let mut new_cards = 0usize;
        let mut learning_cards = 0usize;
        let mut mastered_cards = 0usize;

        for card in cards.values().filter(|c| c.deck_id == deck.id) {
            total_cards += 1;
            if is_card_due_for_session(card, now) {
                due_cards += 1;
            }
            match card.srs.status {
                CardStatus::New => new_cards += 1,
                CardStatus::Learning => learning_cards += 1,
                CardStatus::Review => {}
                CardStatus::Mastered => mastered_cards += 1,
            }
        }

        let progress_percent = if total_cards == 0 {
            0
        } else {
            let learned = total_cards.saturating_sub(new_cards);
            ((learned * 100) / total_cards) as u8
        };

        DeckSummary {
            deck: deck.clone(),
            total_cards,
            due_cards,
            new_cards,
            learning_cards,
            mastered_cards,
            progress_percent,
        }
    }

    fn compute_streak_days(logs: &[ReviewLog], today: NaiveDate) -> u32 {
        if logs.is_empty() {
            return 0;
        }
        let days: HashSet<NaiveDate> = logs.iter().map(|l| l.reviewed_at.date_naive()).collect();

        let mut cursor = if days.contains(&today) {
            today
        } else if let Some(yesterday) = today.pred_opt() {
            if days.contains(&yesterday) {
                yesterday
            } else {
                return 0;
            }
        } else {
            return 0;
        };

        let mut streak = 0u32;
        while days.contains(&cursor) {
            streak += 1;
            match cursor.pred_opt() {
                Some(prev) => cursor = prev,
                None => break,
            }
        }
        streak
    }
}

fn is_card_due_for_session(card: &Card, now: DateTime<Utc>) -> bool {
    if card.srs.is_due(now) {
        return true;
    }
    // Keep recently lapsed "Learning" cards in the active study queue (Anki-style learn-ahead).
    card.srs.status == CardStatus::Learning && card.srs.due_at <= now + Duration::minutes(5)
}

fn sanitize_accent(color: &str) -> String {
    match color.trim().to_ascii_lowercase().as_str() {
        "indigo" | "emerald" | "amber" | "rose" | "sky" | "violet" => {
            color.trim().to_ascii_lowercase()
        }
        _ => "indigo".to_string(),
    }
}

impl VocabRepository for InMemoryCache {
    fn list_deck_summaries(&self, now: DateTime<Utc>) -> Vec<DeckSummary> {
        let guard = self.state.read().expect("cache RwLock poisoned");
        let mut summaries: Vec<DeckSummary> = guard
            .decks
            .values()
            .map(|deck| Self::build_deck_summary(deck, &guard.cards, now))
            .collect();
        summaries.sort_by(|a, b| a.deck.created_at.cmp(&b.deck.created_at));
        summaries
    }

    fn get_deck(&self, deck_id: Uuid) -> Result<Deck, AppError> {
        let guard = self.state.read().expect("cache RwLock poisoned");
        guard
            .decks
            .get(&deck_id)
            .cloned()
            .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy bộ từ {deck_id}")))
    }

    fn get_deck_summary(&self, deck_id: Uuid, now: DateTime<Utc>) -> Result<DeckSummary, AppError> {
        let guard = self.state.read().expect("cache RwLock poisoned");
        let deck = guard
            .decks
            .get(&deck_id)
            .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy bộ từ {deck_id}")))?;
        Ok(Self::build_deck_summary(deck, &guard.cards, now))
    }

    fn create_deck(&self, input: CreateDeckInput) -> Result<DeckSummary, AppError> {
        let name = input.name.trim().to_string();
        if name.is_empty() {
            return Err(AppError::BadRequest(
                "Tên bộ từ không được để trống.".to_string(),
            ));
        }

        let deck = Deck {
            id: Uuid::new_v4(),
            name,
            description: input.description.trim().to_string(),
            accent_color: sanitize_accent(&input.accent_color),
            created_at: Utc::now(),
        };

        let mut guard = self.state.write().expect("cache RwLock poisoned");
        guard.decks.insert(deck.id, deck.clone());
        Ok(Self::build_deck_summary(&deck, &guard.cards, Utc::now()))
    }

    fn delete_deck(&self, deck_id: Uuid) -> Result<(), AppError> {
        let mut guard = self.state.write().expect("cache RwLock poisoned");
        if guard.decks.remove(&deck_id).is_none() {
            return Err(AppError::NotFound(format!(
                "Không tìm thấy bộ từ {deck_id}"
            )));
        }
        guard.cards.retain(|_, card| card.deck_id != deck_id);
        Ok(())
    }

    fn list_cards(&self, deck_id: Uuid, filter: &CardFilter) -> Result<Vec<Card>, AppError> {
        let guard = self.state.read().expect("cache RwLock poisoned");
        if !guard.decks.contains_key(&deck_id) {
            return Err(AppError::NotFound(format!(
                "Không tìm thấy bộ từ {deck_id}"
            )));
        }

        let query = filter.query.trim().to_ascii_lowercase();
        let mut cards: Vec<Card> = guard
            .cards
            .values()
            .filter(|card| card.deck_id == deck_id)
            .filter(|card| {
                if let Some(status) = filter.status {
                    if card.srs.status != status {
                        return false;
                    }
                }
                if query.is_empty() {
                    return true;
                }
                card.word.to_ascii_lowercase().contains(&query)
                    || card.meaning.to_lowercase().contains(&query)
                    || card.example.to_ascii_lowercase().contains(&query)
                    || card.notes.to_lowercase().contains(&query)
            })
            .cloned()
            .collect();

        cards.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok(cards)
    }

    fn get_card(&self, card_id: Uuid) -> Result<Card, AppError> {
        let guard = self.state.read().expect("cache RwLock poisoned");
        guard
            .cards
            .get(&card_id)
            .cloned()
            .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy thẻ từ {card_id}")))
    }

    fn create_card(&self, input: CreateCardInput) -> Result<Card, AppError> {
        let word = input.word.trim().to_string();
        let meaning = input.meaning.trim().to_string();
        if word.is_empty() || meaning.is_empty() {
            return Err(AppError::BadRequest(
                "Từ tiếng Anh và nghĩa tiếng Việt không được để trống.".to_string(),
            ));
        }

        let mut guard = self.state.write().expect("cache RwLock poisoned");
        if !guard.decks.contains_key(&input.deck_id) {
            return Err(AppError::NotFound(format!(
                "Không tìm thấy bộ từ {}",
                input.deck_id
            )));
        }

        let now = Utc::now();
        let card = Card {
            id: Uuid::new_v4(),
            deck_id: input.deck_id,
            word,
            phonetic: input.phonetic.trim().to_string(),
            part_of_speech: if input.part_of_speech.trim().is_empty() {
                "word".to_string()
            } else {
                input.part_of_speech.trim().to_string()
            },
            meaning,
            example: input.example.trim().to_string(),
            example_translation: input.example_translation.trim().to_string(),
            notes: input.notes.trim().to_string(),
            srs: SrsState::new_card(now),
            created_at: now,
        };

        guard.cards.insert(card.id, card.clone());
        Ok(card)
    }

    fn update_card(&self, card_id: Uuid, input: UpdateCardInput) -> Result<Card, AppError> {
        let word = input.word.trim().to_string();
        let meaning = input.meaning.trim().to_string();
        if word.is_empty() || meaning.is_empty() {
            return Err(AppError::BadRequest(
                "Từ tiếng Anh và nghĩa tiếng Việt không được để trống.".to_string(),
            ));
        }

        let mut guard = self.state.write().expect("cache RwLock poisoned");
        let card = guard
            .cards
            .get_mut(&card_id)
            .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy thẻ từ {card_id}")))?;

        card.word = word;
        card.phonetic = input.phonetic.trim().to_string();
        card.part_of_speech = if input.part_of_speech.trim().is_empty() {
            "word".to_string()
        } else {
            input.part_of_speech.trim().to_string()
        };
        card.meaning = meaning;
        card.example = input.example.trim().to_string();
        card.example_translation = input.example_translation.trim().to_string();
        card.notes = input.notes.trim().to_string();

        Ok(card.clone())
    }

    fn delete_card(&self, card_id: Uuid) -> Result<(), AppError> {
        let mut guard = self.state.write().expect("cache RwLock poisoned");
        if guard.cards.remove(&card_id).is_none() {
            return Err(AppError::NotFound(format!(
                "Không tìm thấy thẻ từ {card_id}"
            )));
        }
        Ok(())
    }

    fn reset_card_progress(&self, card_id: Uuid, now: DateTime<Utc>) -> Result<Card, AppError> {
        let mut guard = self.state.write().expect("cache RwLock poisoned");
        let card = guard
            .cards
            .get_mut(&card_id)
            .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy thẻ từ {card_id}")))?;
        card.srs = SrsState::new_card(now);
        Ok(card.clone())
    }

    fn study_queue(
        &self,
        deck_id: Option<Uuid>,
        cram: bool,
        exclude_ids: &[Uuid],
        now: DateTime<Utc>,
    ) -> Vec<Card> {
        let guard = self.state.read().expect("cache RwLock poisoned");
        let excluded: HashSet<Uuid> = exclude_ids.iter().copied().collect();

        let mut cards: Vec<Card> = guard
            .cards
            .values()
            .filter(|c| deck_id.map_or(true, |id| c.deck_id == id))
            .filter(|c| {
                if cram {
                    !excluded.contains(&c.id)
                } else {
                    is_card_due_for_session(c, now)
                }
            })
            .cloned()
            .collect();

        // Priority: Overdue Review/Learning -> New -> Recently lapsed Learning (due in <= 5 min)
        cards.sort_by(|a, b| {
            let rank = |c: &Card| -> u8 {
                if !cram && excluded.contains(&c.id) {
                    return 4;
                }
                if c.srs.status == CardStatus::Learning && !c.srs.is_due(now) {
                    return 3;
                }
                match c.srs.status {
                    CardStatus::Review => 0,
                    CardStatus::Learning => 1,
                    CardStatus::New => 2,
                    CardStatus::Mastered => 3,
                }
            };
            rank(a)
                .cmp(&rank(b))
                .then_with(|| a.srs.due_at.cmp(&b.srs.due_at))
                .then_with(|| a.created_at.cmp(&b.created_at))
        });

        cards
    }

    fn submit_review(
        &self,
        card_id: Uuid,
        rating: ReviewRating,
        now: DateTime<Utc>,
    ) -> Result<(Card, ReviewLog), AppError> {
        let mut guard = self.state.write().expect("cache RwLock poisoned");
        let card = guard
            .cards
            .get_mut(&card_id)
            .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy thẻ từ {card_id}")))?;

        let previous_interval = card.srs.interval_days;
        let updated_srs = apply_review(&card.srs, rating, now);
        let new_interval = updated_srs.interval_days;
        let deck_id = card.deck_id;
        card.srs = updated_srs;
        let updated_card = card.clone();

        let log = ReviewLog {
            id: Uuid::new_v4(),
            card_id,
            deck_id,
            rating,
            reviewed_at: now,
            previous_interval,
            new_interval,
        };
        guard.review_logs.push(log.clone());

        Ok((updated_card, log))
    }

    fn dashboard_stats(&self, now: DateTime<Utc>) -> DashboardStats {
        let guard = self.state.read().expect("cache RwLock poisoned");
        let today = now.date_naive();

        let total_decks = guard.decks.len();
        let total_cards = guard.cards.len();
        let due_today = guard
            .cards
            .values()
            .filter(|c| is_card_due_for_session(c, now))
            .count();
        let mastered_cards = guard
            .cards
            .values()
            .filter(|c| c.srs.status == CardStatus::Mastered)
            .count();

        let today_logs: Vec<&ReviewLog> = guard
            .review_logs
            .iter()
            .filter(|l| l.reviewed_at.date_naive() == today)
            .collect();
        let reviewed_today = today_logs.len();
        let successful_today = today_logs
            .iter()
            .filter(|l| l.rating.is_successful())
            .count();
        let accuracy_today = if reviewed_today == 0 {
            100
        } else {
            ((successful_today * 100) / reviewed_today) as u8
        };

        let streak_days = Self::compute_streak_days(&guard.review_logs, today);

        DashboardStats {
            total_decks,
            total_cards,
            due_today,
            reviewed_today,
            mastered_cards,
            accuracy_today,
            streak_days,
        }
    }

    fn cache_stats(&self) -> CacheStats {
        let snapshot = self.export_snapshot();
        let estimated_json_bytes = serde_json::to_vec(&snapshot).map(|b| b.len()).unwrap_or(0);
        CacheStats {
            decks_count: snapshot.decks.len(),
            cards_count: snapshot.cards.len(),
            review_logs_count: snapshot.review_logs.len(),
            estimated_json_bytes,
            started_at: self.started_at,
        }
    }

    fn export_snapshot(&self) -> CacheSnapshot {
        let guard = self.state.read().expect("cache RwLock poisoned");
        let mut decks: Vec<Deck> = guard.decks.values().cloned().collect();
        decks.sort_by(|a, b| a.created_at.cmp(&b.created_at));
        let mut cards: Vec<Card> = guard.cards.values().cloned().collect();
        cards.sort_by(|a, b| a.created_at.cmp(&b.created_at));

        CacheSnapshot {
            version: 1,
            exported_at: Utc::now(),
            decks,
            cards,
            review_logs: guard.review_logs.clone(),
        }
    }

    fn import_snapshot(&self, snapshot: CacheSnapshot) -> Result<CacheStats, AppError> {
        if snapshot.version != 1 {
            return Err(AppError::BadRequest(format!(
                "Phiên bản snapshot không được hỗ trợ: {}",
                snapshot.version
            )));
        }

        let deck_ids: HashSet<Uuid> = snapshot.decks.iter().map(|d| d.id).collect();
        for card in &snapshot.cards {
            if !deck_ids.contains(&card.deck_id) {
                return Err(AppError::BadRequest(format!(
                    "Thẻ '{}' tham chiếu đến bộ từ không tồn tại.",
                    card.word
                )));
            }
        }

        {
            let mut guard = self.state.write().expect("cache RwLock poisoned");
            guard.decks = snapshot.decks.into_iter().map(|d| (d.id, d)).collect();
            guard.cards = snapshot.cards.into_iter().map(|c| (c.id, c)).collect();
            guard.review_logs = snapshot.review_logs;
        }

        Ok(self.cache_stats())
    }

    fn reset_to_seed(&self) -> CacheStats {
        let now = Utc::now();
        let seed = build_seed_data(now);
        {
            let mut guard = self.state.write().expect("cache RwLock poisoned");
            guard.decks = seed.decks.into_iter().map(|d| (d.id, d)).collect();
            guard.cards = seed.cards.into_iter().map(|c| (c.id, c)).collect();
            guard.review_logs.clear();
        }
        self.cache_stats()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deck_and_card_crud_with_cascade_delete() {
        let cache = InMemoryCache::new_empty();
        let deck = cache
            .create_deck(CreateDeckInput {
                name: "Business".to_string(),
                description: "Work vocab".to_string(),
                accent_color: "sky".to_string(),
            })
            .unwrap();

        let card = cache
            .create_card(CreateCardInput {
                deck_id: deck.deck.id,
                word: "delegate".to_string(),
                phonetic: "/ˈdel.ɪ.ɡeɪt/".to_string(),
                part_of_speech: "verb".to_string(),
                meaning: "ủy quyền, giao việc".to_string(),
                example: "Good leaders delegate effectively.".to_string(),
                example_translation: "Người lãnh đạo giỏi biết giao việc hiệu quả.".to_string(),
                notes: String::new(),
            })
            .unwrap();

        let filtered = cache
            .list_cards(
                deck.deck.id,
                &CardFilter {
                    query: "giao việc".to_string(),
                    status: Some(CardStatus::New),
                },
            )
            .unwrap();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id, card.id);

        cache.delete_deck(deck.deck.id).unwrap();
        assert!(cache.get_card(card.id).is_err());
    }

    #[test]
    fn export_and_import_preserves_srs_and_logs() {
        let cache = InMemoryCache::with_seed_data();
        let now = Utc::now();
        let queue = cache.study_queue(None, false, &[], now);
        assert!(!queue.is_empty());

        let first = &queue[0];
        cache
            .submit_review(first.id, ReviewRating::Good, now)
            .unwrap();

        let snapshot = cache.export_snapshot();
        assert_eq!(snapshot.review_logs.len(), 1);

        let restored = InMemoryCache::new_empty();
        restored.import_snapshot(snapshot).unwrap();

        let restored_card = restored.get_card(first.id).unwrap();
        assert_eq!(restored_card.srs.repetitions, 1);
        assert_eq!(restored.dashboard_stats(now).reviewed_today, 1);
    }
}
