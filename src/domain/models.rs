use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardStatus {
    New,
    Learning,
    Review,
    Mastered,
}

impl CardStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            CardStatus::New => "new",
            CardStatus::Learning => "learning",
            CardStatus::Review => "review",
            CardStatus::Mastered => "mastered",
        }
    }

    pub fn from_filter(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "new" => Some(CardStatus::New),
            "learning" => Some(CardStatus::Learning),
            "review" => Some(CardStatus::Review),
            "mastered" => Some(CardStatus::Mastered),
            _ => None,
        }
    }

    pub fn label_vi(&self) -> &'static str {
        match self {
            CardStatus::New => "Mới",
            CardStatus::Learning => "Đang học",
            CardStatus::Review => "Đang ôn",
            CardStatus::Mastered => "Đã thuộc",
        }
    }

    pub fn badge_class(&self) -> &'static str {
        match self {
            CardStatus::New => "bg-[#f1f4f3] text-[#4b5a59]",
            CardStatus::Learning => "bg-[#fff5e4] text-[#b4690e]",
            CardStatus::Review => "bg-[#eaf6f4] text-[#0a3d3b]",
            CardStatus::Mastered => "bg-[#dff5ee] text-[#0e6b5c]",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewRating {
    Again,
    Hard,
    Good,
    Easy,
}

impl ReviewRating {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "again" | "1" => Some(ReviewRating::Again),
            "hard" | "2" => Some(ReviewRating::Hard),
            "good" | "3" => Some(ReviewRating::Good),
            "easy" | "4" => Some(ReviewRating::Easy),
            _ => None,
        }
    }

    pub fn is_successful(&self) -> bool {
        !matches!(self, ReviewRating::Again)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SrsState {
    pub repetitions: u32,
    pub interval_days: u32,
    pub ease_factor: f64,
    pub due_at: DateTime<Utc>,
    pub lapses: u32,
    pub status: CardStatus,
}

impl SrsState {
    pub fn new_card(now: DateTime<Utc>) -> Self {
        Self {
            repetitions: 0,
            interval_days: 0,
            ease_factor: 2.5,
            due_at: now,
            lapses: 0,
            status: CardStatus::New,
        }
    }

    pub fn is_due(&self, now: DateTime<Utc>) -> bool {
        self.due_at <= now
    }

    pub fn due_label(&self, now: DateTime<Utc>) -> String {
        if self.status == CardStatus::New {
            return "Chưa học".to_string();
        }
        if self.status == CardStatus::Mastered {
            return "Đã thành thạo".to_string();
        }
        let secs = self.due_at.signed_duration_since(now).num_seconds();
        if secs <= 0 {
            "Đến hạn ngay".to_string()
        } else if secs < 60 {
            format!("Sau {} giây", secs.max(1))
        } else if secs < 3_540 {
            format!("Sau {} phút", (secs + 59) / 60)
        } else if secs < 86_400 {
            format!("Sau {} giờ", ((secs + 1_800) / 3_600).max(1))
        } else {
            format!("Sau {} ngày", (secs + 43_200) / 86_400)
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Deck {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub accent_color: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub level: String,
    #[serde(default)]
    pub is_custom: bool,
    #[serde(default)]
    pub is_saved: bool,
    #[serde(default)]
    pub completed_runs: u32,
    pub created_at: DateTime<Utc>,
}

impl Deck {
    pub fn in_my_decks(&self) -> bool {
        self.is_custom || self.is_saved
    }

    pub fn level_badge_class(&self) -> &'static str {
        match self.level.as_str() {
            "A1" => "bg-[#fef3c7] text-[#92400e]",
            "A2" => "bg-[#dcfce7] text-[#166534]",
            "B1" => "bg-[#dbeafe] text-[#1e40af]",
            "B2" => "bg-[#ede9fe] text-[#5b21b6]",
            "C1" => "bg-[#ffe4e6] text-[#9f1239]",
            _ => "bg-[#f1f4f3] text-[#4b5a59]",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Card {
    pub id: Uuid,
    pub deck_id: Uuid,
    pub word: String,
    pub phonetic: String,
    pub part_of_speech: String,
    pub meaning: String,
    pub example: String,
    pub example_translation: String,
    pub notes: String,
    pub srs: SrsState,
    pub created_at: DateTime<Utc>,
}

impl Card {
    pub fn due_label_now(&self) -> String {
        self.srs.due_label(Utc::now())
    }

    pub fn pos_label_vi(&self) -> &'static str {
        match self.part_of_speech.trim().to_ascii_lowercase().as_str() {
            "noun" | "n" => "Danh từ",
            "verb" | "v" => "Động từ",
            "adj" | "adjective" => "Tính từ",
            "adv" | "adverb" => "Trạng từ",
            "phrasal verb" => "Cụm động từ",
            "idiom" => "Thành ngữ",
            "phrase" => "Cụm từ",
            "prep" | "preposition" => "Giới từ",
            "pronoun" => "Đại từ",
            "conjunction" => "Liên từ",
            "determiner" | "quantifier" => "Lượng từ",
            "noun / verb" | "verb / noun" => "Danh từ / Động từ",
            "adj / verb" | "verb / adj" => "Tính từ / Động từ",
            "adj / noun" | "noun / adj" => "Tính từ / Danh từ",
            _ => "Từ vựng",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewLog {
    pub id: Uuid,
    pub card_id: Uuid,
    pub deck_id: Uuid,
    pub rating: ReviewRating,
    pub reviewed_at: DateTime<Utc>,
    pub previous_interval: u32,
    pub new_interval: u32,
}

#[derive(Debug, Clone)]
pub struct DeckSummary {
    pub deck: Deck,
    pub total_cards: usize,
    pub due_cards: usize,
    pub new_cards: usize,
    pub learning_cards: usize,
    pub mastered_cards: usize,
    pub progress_percent: u8,
}

#[derive(Debug, Clone)]
pub struct DashboardStats {
    pub total_decks: usize,
    pub total_cards: usize,
    pub due_today: usize,
    pub reviewed_today: usize,
    pub mastered_cards: usize,
    pub accuracy_today: u8,
    pub streak_days: u32,
}

#[derive(Debug, Clone)]
pub struct ReviewOverviewStats {
    pub studied_cards: usize,
    pub due_now: usize,
    pub upcoming_review: usize,
    pub learning_cards: usize,
    pub review_cards: usize,
    pub mastered_cards: usize,
    pub total_reviews: usize,
    pub accuracy_overall: u8,
}

impl ReviewOverviewStats {
    pub fn bar_height(&self, count: &usize) -> u8 {
        let count = *count;
        let max_val = self
            .learning_cards
            .max(self.review_cards)
            .max(self.mastered_cards)
            .max(self.studied_cards)
            .max(1);
        let pct = (count * 100) / max_val;
        (pct as u8).max(if count > 0 { 16 } else { 8 })
    }
}

#[derive(Debug, Clone)]
pub struct ReviewWordItem {
    pub card: Card,
    pub deck_name: String,
    pub is_due_now: bool,
    pub due_label: String,
}

#[derive(Debug, Clone)]
pub struct CreateDeckInput {
    pub name: String,
    pub description: String,
    pub accent_color: String,
    pub category: String,
    pub level: String,
}

#[derive(Debug, Clone, Default)]
pub struct DeckFilter {
    pub query: String,
    pub category: String,
    pub level: String,
}

#[derive(Debug, Clone)]
pub struct CreateCardInput {
    pub deck_id: Uuid,
    pub word: String,
    pub phonetic: String,
    pub part_of_speech: String,
    pub meaning: String,
    pub example: String,
    pub example_translation: String,
    pub notes: String,
}

#[derive(Debug, Clone)]
pub struct UpdateCardInput {
    pub word: String,
    pub phonetic: String,
    pub part_of_speech: String,
    pub meaning: String,
    pub example: String,
    pub example_translation: String,
    pub notes: String,
}

#[derive(Debug, Clone, Default)]
pub struct CardFilter {
    pub query: String,
    pub status: Option<CardStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheSnapshot {
    pub version: u32,
    pub exported_at: DateTime<Utc>,
    pub decks: Vec<Deck>,
    pub cards: Vec<Card>,
    pub review_logs: Vec<ReviewLog>,
}
