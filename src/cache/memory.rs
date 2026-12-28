use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use chrono::{DateTime, Duration, NaiveDate, Utc};
use uuid::Uuid;

use crate::cache::seed::build_seed_data;
use crate::cache::VocabRepository;
use crate::db::{DbOp, DbWriter};
use crate::domain::models::{
    CacheSnapshot, CacheStats, Card, CardFilter, CardStatus, CreateCardInput, CreateDeckInput,
    DashboardStats, Deck, DeckFilter, DeckSummary, ReviewLog, ReviewOverviewStats, ReviewRating,
    ReviewWordItem, SrsState, UpdateCardInput,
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
    storage_path: Option<PathBuf>,
    db: Option<DbWriter>,
}

impl InMemoryCache {
    pub fn new_empty() -> Self {
        Self {
            state: Arc::new(RwLock::new(CacheState::default())),
            started_at: Utc::now(),
            storage_path: None,
            db: None,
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
            storage_path: None,
            db: None,
        }
    }

    /// Initializes from normalized PostgreSQL rows, or bulk-seeds a brand-new user into PostgreSQL.
    pub fn from_db(loaded: Option<(Vec<Deck>, Vec<Card>, Vec<ReviewLog>)>, writer: DbWriter) -> Self {
        let now = Utc::now();
        match loaded {
            Some((decks, cards, review_logs)) => {
                let mut state = CacheState::default();
                for deck in decks {
                    state.decks.insert(deck.id, deck);
                }
                for card in cards {
                    state.cards.insert(card.id, card);
                }
                state.review_logs = review_logs;
                Self {
                    state: Arc::new(RwLock::new(state)),
                    started_at: now,
                    storage_path: None,
                    db: Some(writer),
                }
            }
            None => {
                let seed = build_seed_data(now);
                writer.send(DbOp::ReplaceAllVocab {
                    user_id: writer.user_id(),
                    decks: seed.decks.clone(),
                    cards: seed.cards.clone(),
                    review_logs: Vec::new(),
                });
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
                    storage_path: None,
                    db: Some(writer),
                }
            }
        }
    }

    /// Loads state from a JSON file if it exists, otherwise initializes from seed data
    /// and writes the initial JSON file. Every mutation automatically persists to this file.
    pub fn open_or_seed(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let now = Utc::now();

        if path.exists() {
            match fs::read_to_string(&path)
                .ok()
                .and_then(|raw| serde_json::from_str::<CacheSnapshot>(&raw).ok())
            {
                Some(snapshot) if snapshot.version == 1 => {
                    let mut state = CacheState::default();
                    for deck in snapshot.decks {
                        state.decks.insert(deck.id, deck);
                    }
                    for card in snapshot.cards {
                        state.cards.insert(card.id, card);
                    }
                    state.review_logs = snapshot.review_logs;
                    tracing::info!(
                        "Đã nạp {} bộ thẻ và {} từ vựng từ {}",
                        state.decks.len(),
                        state.cards.len(),
                        path.display()
                    );
                    return Self {
                        state: Arc::new(RwLock::new(state)),
                        started_at: now,
                        storage_path: Some(path),
                        db: None,
                    };
                }
                _ => {
                    tracing::warn!(
                        "Không thể đọc file {}, sẽ khởi tạo lại từ thư viện mẫu.",
                        path.display()
                    );
                }
            }
        }

        let mut cache = Self::with_seed_data();
        cache.storage_path = Some(path);
        cache.persist_if_configured();
        cache
    }

    fn persist_if_configured(&self) {
        let Some(path) = self.storage_path.as_ref() else {
            return;
        };
        if let Err(err) = self.save_snapshot_atomic(path) {
            tracing::error!("Lỗi khi lưu dữ liệu ra {}: {err}", path.display());
        }
    }

    fn save_snapshot_atomic(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        let snapshot = self.export_snapshot();
        let json = serde_json::to_string_pretty(&snapshot).map_err(|e| e.to_string())?;
        let tmp_path = path.with_extension("json.tmp");
        fs::write(&tmp_path, json).map_err(|e| e.to_string())?;
        fs::rename(&tmp_path, path).map_err(|e| e.to_string())?;
        Ok(())
    }

    fn build_deck_summary(deck: &Deck, cards: &HashMap<Uuid, Card>, now: DateTime<Utc>) -> DeckSummary {
        let mut total_cards = 0usize;
        let mut due_cards = 0usize;
        let mut new_cards = 0usize;
        let mut learning_cards = 0usize;
        let mut mastered_cards = 0usize;

        for card in cards.values().filter(|c| c.deck_id == deck.id) {
            total_cards += 1;
            if is_card_due_for_review_pool(card, now) {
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

/// A card is due for the global "Các từ cần ôn" queue only if:
/// - It has already been studied and is NOT mastered (`Learning` or `Review`)
/// - Its scheduled review time has arrived (`due_at <= now`)
fn is_card_due_for_review_pool(card: &Card, now: DateTime<Utc>) -> bool {
    matches!(card.srs.status, CardStatus::Learning | CardStatus::Review) && card.srs.is_due(now)
}

fn sanitize_accent(color: &str) -> String {
    match color.trim().to_ascii_lowercase().as_str() {
        "indigo" | "emerald" | "amber" | "rose" | "sky" | "violet" => {
            color.trim().to_ascii_lowercase()
        }
        _ => "indigo".to_string(),
    }
}

fn sanitize_level(level: &str) -> String {
    match level.trim().to_ascii_uppercase().as_str() {
        "A1" => "A1".to_string(),
        "A2" => "A2".to_string(),
        "B1" => "B1".to_string(),
        "B2" => "B2".to_string(),
        "C1" => "C1".to_string(),
        _ => String::new(),
    }
}

fn level_rank(level: &str) -> u8 {
    match level {
        "A1" => 1,
        "A2" => 2,
        "B1" => 3,
        "B2" => 4,
        "C1" => 5,
        _ => 9,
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

    fn list_my_decks(&self, now: DateTime<Utc>) -> Vec<DeckSummary> {
        let guard = self.state.read().expect("cache RwLock poisoned");
        let mut summaries: Vec<DeckSummary> = guard
            .decks
            .values()
            .filter(|deck| deck.in_my_decks())
            .map(|deck| Self::build_deck_summary(deck, &guard.cards, now))
            .collect();
        // Custom decks first (newest first), then saved library decks by level
        summaries.sort_by(|a, b| {
            b.deck
                .is_custom
                .cmp(&a.deck.is_custom)
                .then_with(|| b.deck.created_at.cmp(&a.deck.created_at))
        });
        summaries
    }

    fn list_custom_decks(&self) -> Vec<Deck> {
        let guard = self.state.read().expect("cache RwLock poisoned");
        let mut decks: Vec<Deck> = guard
            .decks
            .values()
            .filter(|d| d.is_custom)
            .cloned()
            .collect();
        decks.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        decks
    }

    fn list_library_decks(&self, filter: &DeckFilter, now: DateTime<Utc>) -> Vec<DeckSummary> {
        let guard = self.state.read().expect("cache RwLock poisoned");
        let q = filter.query.trim().to_lowercase();
        let cat = filter.category.trim().to_lowercase();
        let lvl = filter.level.trim().to_ascii_uppercase();

        let mut summaries: Vec<DeckSummary> = guard
            .decks
            .values()
            .filter(|deck| !deck.is_custom)
            .filter(|deck| {
                if !lvl.is_empty() && deck.level.to_ascii_uppercase() != lvl {
                    return false;
                }
                if !cat.is_empty() && deck.category.to_lowercase() != cat {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                if deck.name.to_lowercase().contains(&q)
                    || deck.description.to_lowercase().contains(&q)
                    || deck.category.to_lowercase().contains(&q)
                    || deck.level.to_lowercase().contains(&q)
                {
                    return true;
                }
                guard.cards.values().any(|c| {
                    c.deck_id == deck.id
                        && (c.word.to_lowercase().contains(&q)
                            || c.meaning.to_lowercase().contains(&q))
                })
            })
            .map(|deck| Self::build_deck_summary(deck, &guard.cards, now))
            .collect();

        summaries.sort_by(|a, b| {
            level_rank(&a.deck.level)
                .cmp(&level_rank(&b.deck.level))
                .then_with(|| a.deck.created_at.cmp(&b.deck.created_at))
        });
        summaries
    }

    fn list_categories(&self) -> Vec<String> {
        let guard = self.state.read().expect("cache RwLock poisoned");
        let mut set: Vec<String> = guard
            .decks
            .values()
            .filter(|d| !d.is_custom && !d.category.trim().is_empty())
            .map(|d| d.category.clone())
            .collect();
        set.sort();
        set.dedup();
        set
    }

    fn toggle_save_deck(&self, deck_id: Uuid, now: DateTime<Utc>) -> Result<DeckSummary, AppError> {
        let summary = {
            let mut guard = self.state.write().expect("cache RwLock poisoned");
            let deck = guard
                .decks
                .get_mut(&deck_id)
                .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy bộ từ {deck_id}")))?;
            if !deck.is_custom {
                deck.is_saved = !deck.is_saved;
            }
            let cloned = deck.clone();
            Self::build_deck_summary(&cloned, &guard.cards, now)
        };
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::UpsertDeck {
                user_id: db.user_id(),
                deck: summary.deck.clone(),
            });
        }
        self.persist_if_configured();
        Ok(summary)
    }

    fn increment_deck_completed_runs(&self, deck_id: Uuid) -> Result<u32, AppError> {
        let (runs, deck_cloned) = {
            let mut guard = self.state.write().expect("cache RwLock poisoned");
            let deck = guard
                .decks
                .get_mut(&deck_id)
                .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy bộ từ {deck_id}")))?;
            deck.completed_runs = deck.completed_runs.saturating_add(1);
            (deck.completed_runs, deck.clone())
        };
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::UpsertDeck {
                user_id: db.user_id(),
                deck: deck_cloned,
            });
        }
        self.persist_if_configured();
        Ok(runs)
    }

    fn add_card_to_my_deck(
        &self,
        card_id: Uuid,
        target_deck_id: Option<Uuid>,
    ) -> Result<(Deck, bool), AppError> {
        let (result, created_deck, created_card) = {
            let mut guard = self.state.write().expect("cache RwLock poisoned");
            let source = guard
                .cards
                .get(&card_id)
                .cloned()
                .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy thẻ từ {card_id}")))?;

            let mut new_deck_opt = None;
            let target_deck = if let Some(tid) = target_deck_id {
                guard
                    .decks
                    .get(&tid)
                    .cloned()
                    .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy bộ từ {tid}")))?
            } else if let Some(existing) = guard
                .decks
                .values()
                .find(|d| d.is_custom && d.name == "Từ vựng đã lưu")
                .cloned()
            {
                existing
            } else {
                let new_deck = Deck {
                    id: Uuid::new_v4(),
                    name: "Từ vựng đã lưu".to_string(),
                    description: "Các từ vựng bạn lưu lại trong quá trình ôn tập.".to_string(),
                    accent_color: "indigo".to_string(),
                    category: "Đã lưu".to_string(),
                    level: String::new(),
                    is_custom: true,
                    is_saved: false,
                    completed_runs: 0,
                    created_at: Utc::now(),
                };
                guard.decks.insert(new_deck.id, new_deck.clone());
                new_deck_opt = Some(new_deck.clone());
                new_deck
            };

            let word_key = source.word.trim().to_ascii_lowercase();
            let already_exists = guard.cards.values().any(|c| {
                c.deck_id == target_deck.id && c.word.trim().to_ascii_lowercase() == word_key
            });

            if already_exists {
                ((target_deck, false), new_deck_opt, None)
            } else {
                let now = Utc::now();
                let copy = Card {
                    id: Uuid::new_v4(),
                    deck_id: target_deck.id,
                    word: source.word,
                    phonetic: source.phonetic,
                    part_of_speech: source.part_of_speech,
                    meaning: source.meaning,
                    example: source.example,
                    example_translation: source.example_translation,
                    notes: source.notes,
                    srs: SrsState::new_card(now),
                    created_at: now,
                };
                guard.cards.insert(copy.id, copy.clone());
                ((target_deck, true), new_deck_opt, Some(copy))
            }
        };
        if let Some(db) = self.db.as_ref() {
            if let Some(d) = created_deck {
                db.send(DbOp::UpsertDeck {
                    user_id: db.user_id(),
                    deck: d,
                });
            }
            if let Some(c) = created_card {
                db.send(DbOp::UpsertCard {
                    user_id: db.user_id(),
                    card: c,
                });
            }
        }
        self.persist_if_configured();
        Ok(result)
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

        let category = if input.category.trim().is_empty() {
            "Tự tạo".to_string()
        } else {
            input.category.trim().to_string()
        };

        let deck = Deck {
            id: Uuid::new_v4(),
            name,
            description: input.description.trim().to_string(),
            accent_color: sanitize_accent(&input.accent_color),
            category,
            level: sanitize_level(&input.level),
            is_custom: true,
            is_saved: false,
            completed_runs: 0,
            created_at: Utc::now(),
        };

        let summary = {
            let mut guard = self.state.write().expect("cache RwLock poisoned");
            guard.decks.insert(deck.id, deck.clone());
            Self::build_deck_summary(&deck, &guard.cards, Utc::now())
        };
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::UpsertDeck {
                user_id: db.user_id(),
                deck: summary.deck.clone(),
            });
        }
        self.persist_if_configured();
        Ok(summary)
    }

    fn delete_deck(&self, deck_id: Uuid) -> Result<(), AppError> {
        {
            let mut guard = self.state.write().expect("cache RwLock poisoned");
            if guard.decks.remove(&deck_id).is_none() {
                return Err(AppError::NotFound(format!(
                    "Không tìm thấy bộ từ {deck_id}"
                )));
            }
            guard.cards.retain(|_, card| card.deck_id != deck_id);
        }
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::DeleteDeck {
                user_id: db.user_id(),
                deck_id,
            });
        }
        self.persist_if_configured();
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

        let card = {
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
            card
        };
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::UpsertCard {
                user_id: db.user_id(),
                card: card.clone(),
            });
        }
        self.persist_if_configured();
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

        let updated = {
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

            card.clone()
        };
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::UpsertCard {
                user_id: db.user_id(),
                card: updated.clone(),
            });
        }
        self.persist_if_configured();
        Ok(updated)
    }

    fn delete_card(&self, card_id: Uuid) -> Result<(), AppError> {
        {
            let mut guard = self.state.write().expect("cache RwLock poisoned");
            if guard.cards.remove(&card_id).is_none() {
                return Err(AppError::NotFound(format!(
                    "Không tìm thấy thẻ từ {card_id}"
                )));
            }
        }
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::DeleteCard {
                user_id: db.user_id(),
                card_id,
            });
        }
        self.persist_if_configured();
        Ok(())
    }

    fn reset_card_progress(&self, card_id: Uuid, now: DateTime<Utc>) -> Result<Card, AppError> {
        let updated = {
            let mut guard = self.state.write().expect("cache RwLock poisoned");
            let card = guard
                .cards
                .get_mut(&card_id)
                .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy thẻ từ {card_id}")))?;
            card.srs = SrsState::new_card(now);
            card.clone()
        };
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::UpsertCard {
                user_id: db.user_id(),
                card: updated.clone(),
            });
        }
        self.persist_if_configured();
        Ok(updated)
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

        // When studying a specific deck, walk cleanly from card #1 to card #N
        // excluding cards already completed in this pass.
        if let Some(id) = deck_id {
            let mut cards: Vec<Card> = guard
                .cards
                .values()
                .filter(|c| c.deck_id == id && !excluded.contains(&c.id))
                .cloned()
                .collect();
            cards.sort_by(|a, b| a.created_at.cmp(&b.created_at));
            return cards;
        }

        // Global review mode ("Các từ cần ôn"):
        // - Normal mode: only non-mastered studied cards whose due_at <= now.
        // - Cram mode: all non-mastered studied cards (excluding already seen in this session).
        let mut cards: Vec<Card> = guard
            .cards
            .values()
            .filter(|c| {
                if cram {
                    matches!(c.srs.status, CardStatus::Learning | CardStatus::Review)
                        && !excluded.contains(&c.id)
                } else {
                    is_card_due_for_review_pool(c, now) && !excluded.contains(&c.id)
                }
            })
            .cloned()
            .collect();

        cards.sort_by(|a, b| {
            a.srs
                .due_at
                .cmp(&b.srs.due_at)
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
        let result = {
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
            (updated_card, log)
        };
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::UpsertCard {
                user_id: db.user_id(),
                card: result.0.clone(),
            });
            db.send(DbOp::InsertReviewLog {
                user_id: db.user_id(),
                log: result.1.clone(),
            });
        }
        self.persist_if_configured();
        Ok(result)
    }

    fn mark_card_mastered(
        &self,
        card_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<(Card, ReviewLog), AppError> {
        let result = {
            let mut guard = self.state.write().expect("cache RwLock poisoned");
            let card = guard
                .cards
                .get_mut(&card_id)
                .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy thẻ từ {card_id}")))?;

            let previous_interval = card.srs.interval_days;
            let new_interval = card.srs.interval_days.max(30);
            card.srs.repetitions = card.srs.repetitions.max(4);
            card.srs.interval_days = new_interval;
            card.srs.ease_factor = card.srs.ease_factor.max(2.6);
            card.srs.due_at = now + Duration::days(new_interval as i64);
            card.srs.status = CardStatus::Mastered;

            let deck_id = card.deck_id;
            let updated_card = card.clone();

            let log = ReviewLog {
                id: Uuid::new_v4(),
                card_id,
                deck_id,
                rating: ReviewRating::Easy,
                reviewed_at: now,
                previous_interval,
                new_interval,
            };
            guard.review_logs.push(log.clone());
            (updated_card, log)
        };
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::UpsertCard {
                user_id: db.user_id(),
                card: result.0.clone(),
            });
            db.send(DbOp::InsertReviewLog {
                user_id: db.user_id(),
                log: result.1.clone(),
            });
        }
        self.persist_if_configured();
        Ok(result)
    }

    fn dashboard_stats(&self, now: DateTime<Utc>) -> DashboardStats {
        let guard = self.state.read().expect("cache RwLock poisoned");
        let today = now.date_naive();

        let total_decks = guard.decks.len();
        let total_cards = guard.cards.len();
        let due_today = guard
            .cards
            .values()
            .filter(|c| is_card_due_for_review_pool(c, now))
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

    fn review_overview_stats(&self, now: DateTime<Utc>) -> ReviewOverviewStats {
        let guard = self.state.read().expect("cache RwLock poisoned");

        let mut learning_cards = 0usize;
        let mut review_cards = 0usize;
        let mut mastered_cards = 0usize;
        let mut due_now = 0usize;
        let mut upcoming_review = 0usize;

        for card in guard.cards.values() {
            match card.srs.status {
                CardStatus::New => {}
                CardStatus::Learning => {
                    learning_cards += 1;
                    if card.srs.is_due(now) {
                        due_now += 1;
                    } else {
                        upcoming_review += 1;
                    }
                }
                CardStatus::Review => {
                    review_cards += 1;
                    if card.srs.is_due(now) {
                        due_now += 1;
                    } else {
                        upcoming_review += 1;
                    }
                }
                CardStatus::Mastered => {
                    mastered_cards += 1;
                }
            }
        }

        let studied_cards = learning_cards + review_cards + mastered_cards;
        let total_reviews = guard.review_logs.len();
        let successful = guard
            .review_logs
            .iter()
            .filter(|l| l.rating.is_successful())
            .count();
        let accuracy_overall = if total_reviews == 0 {
            0
        } else {
            ((successful * 100) / total_reviews) as u8
        };

        ReviewOverviewStats {
            studied_cards,
            due_now,
            upcoming_review,
            learning_cards,
            review_cards,
            mastered_cards,
            total_reviews,
            accuracy_overall,
        }
    }

    fn list_review_words(&self, filter: &str, now: DateTime<Utc>) -> Vec<ReviewWordItem> {
        let guard = self.state.read().expect("cache RwLock poisoned");
        let mode = filter.trim().to_ascii_lowercase();

        let mut items: Vec<ReviewWordItem> = guard
            .cards
            .values()
            .filter(|c| match mode.as_str() {
                "due" => is_card_due_for_review_pool(c, now),
                "upcoming" => {
                    matches!(c.srs.status, CardStatus::Learning | CardStatus::Review)
                        && !c.srs.is_due(now)
                }
                "learning" => c.srs.status == CardStatus::Learning,
                "review" => c.srs.status == CardStatus::Review,
                "mastered" => c.srs.status == CardStatus::Mastered,
                "all_studied" => c.srs.status != CardStatus::New,
                // Default ("pending"): all non-mastered studied cards (due first, then upcoming)
                _ => matches!(c.srs.status, CardStatus::Learning | CardStatus::Review),
            })
            .map(|c| {
                let deck_name = guard
                    .decks
                    .get(&c.deck_id)
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| "Từ vựng".to_string());
                let is_due_now = is_card_due_for_review_pool(c, now);
                let due_label = c.srs.due_label(now);
                ReviewWordItem {
                    card: c.clone(),
                    deck_name,
                    is_due_now,
                    due_label,
                }
            })
            .collect();

        // Due cards first, then soonest due_at first
        items.sort_by(|a, b| {
            b.is_due_now
                .cmp(&a.is_due_now)
                .then_with(|| a.card.srs.due_at.cmp(&b.card.srs.due_at))
        });

        items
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

        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::ReplaceAllVocab {
                user_id: db.user_id(),
                decks: snapshot.decks.clone(),
                cards: snapshot.cards.clone(),
                review_logs: snapshot.review_logs.clone(),
            });
        }

        {
            let mut guard = self.state.write().expect("cache RwLock poisoned");
            guard.decks = snapshot.decks.into_iter().map(|d| (d.id, d)).collect();
            guard.cards = snapshot.cards.into_iter().map(|c| (c.id, c)).collect();
            guard.review_logs = snapshot.review_logs;
        }

        self.persist_if_configured();
        Ok(self.cache_stats())
    }

    fn reset_to_seed(&self) -> CacheStats {
        let now = Utc::now();
        let seed = build_seed_data(now);
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::ReplaceAllVocab {
                user_id: db.user_id(),
                decks: seed.decks.clone(),
                cards: seed.cards.clone(),
                review_logs: Vec::new(),
            });
        }
        {
            let mut guard = self.state.write().expect("cache RwLock poisoned");
            guard.decks = seed.decks.into_iter().map(|d| (d.id, d)).collect();
            guard.cards = seed.cards.into_iter().map(|c| (c.id, c)).collect();
            guard.review_logs.clear();
        }
        self.persist_if_configured();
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
                category: "Kinh doanh".to_string(),
                level: "B2".to_string(),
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
