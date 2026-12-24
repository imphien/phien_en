use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use uuid::Uuid;

use crate::domain::models::{Card, Deck, SrsState};

pub struct SeedData {
    pub decks: Vec<Deck>,
    pub cards: Vec<Card>,
}

#[derive(Debug, Deserialize)]
struct SeedWordJson {
    w: String,
    #[serde(default)]
    p: String,
    #[serde(default)]
    pos: String,
    m: String,
    #[serde(default)]
    e: String,
    #[serde(default)]
    ev: String,
    #[serde(default)]
    n: String,
}

#[derive(Debug, Deserialize)]
struct SeedDeckJson {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    category: String,
    #[serde(default)]
    level: String,
    words: Vec<SeedWordJson>,
}

const VOCAB_BATCHES: &[&str] = &[
    include_str!("../../data/vocab/batch1.json"),
    include_str!("../../data/vocab/batch2.json"),
    include_str!("../../data/vocab/batch3.json"),
    include_str!("../../data/vocab/batch4.json"),
    include_str!("../../data/vocab/batch5.json"),
    include_str!("../../data/vocab/batch6.json"),
];

pub fn build_seed_data(now: DateTime<Utc>) -> SeedData {
    let mut parsed_decks: Vec<SeedDeckJson> = Vec::new();
    for raw in VOCAB_BATCHES {
        let mut batch: Vec<SeedDeckJson> =
            serde_json::from_str(raw).expect("dữ liệu thư viện từ vựng JSON không hợp lệ");
        parsed_decks.append(&mut batch);
    }

    let total_decks = parsed_decks.len() as i64;
    let mut decks = Vec::with_capacity(parsed_decks.len());
    let mut cards = Vec::new();
    let mut card_offset = 0i64;

    for (deck_idx, spec) in parsed_decks.into_iter().enumerate() {
        let deck_id = Uuid::new_v4();
        decks.push(Deck {
            id: deck_id,
            name: spec.name,
            description: spec.description,
            accent_color: "indigo".to_string(),
            category: spec.category,
            level: spec.level,
            is_custom: false,
            is_saved: false,
            completed_runs: 0,
            created_at: now - Duration::days(total_decks - deck_idx as i64),
        });

        for word in spec.words {
            card_offset += 1;
            cards.push(Card {
                id: Uuid::new_v4(),
                deck_id,
                word: word.w,
                phonetic: word.p,
                part_of_speech: if word.pos.is_empty() {
                    "word".to_string()
                } else {
                    word.pos
                },
                meaning: word.m,
                example: word.e,
                example_translation: word.ev,
                notes: word.n,
                srs: SrsState::new_card(now),
                created_at: now - Duration::seconds(10_000 - card_offset),
            });
        }
    }

    SeedData { decks, cards }
}
