use std::collections::HashMap;
use std::fs;

use chrono::{DateTime, Utc};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::db::queries;
use crate::db::seed_data::build_seed_data;
use crate::domain::models::{CacheSnapshot, Card, Deck};

#[derive(Debug, Clone, Default)]
pub struct SeedReport {
    pub decks_added: usize,
    pub cards_added: usize,
    pub total_decks: usize,
    pub total_cards: usize,
}

/// Non-destructive, idempotent vocabulary seeder for a single user in PostgreSQL.
/// - Checks all 32 curated library decks (1,390 words) from `data/vocab/batch1..6.json`.
/// - Inserts any missing library deck + its cards, and backfills cards if an existing
///   library deck somehow has 0 cards.
/// - NEVER deletes or resets existing custom decks, saved status, or SRS review history.
pub async fn seed_user_vocab_if_missing(
    pool: &PgPool,
    user_id: Uuid,
) -> Result<SeedReport, String> {
    let existing_rows = sqlx::query(
        r#"
        SELECT d.id, d.name, d.cefr_level, COUNT(c.id) AS card_count
        FROM public.decks d
        LEFT JOIN public.cards c ON c.deck_id = d.id
        WHERE d.user_id = $1 AND d.is_custom = FALSE
        GROUP BY d.id, d.name, d.cefr_level
        "#,
    )
    .persistent(false)
    .bind(user_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("seed_user_vocab_if_missing query existing: {e}"))?;

    // Map (normalized_name, level) -> (deck_id, card_count)
    let mut existing_map: HashMap<(String, String), (Uuid, i64)> = HashMap::new();
    for row in existing_rows {
        let id: Uuid = row.get("id");
        let name: String = row.get("name");
        let level: String = row.get("cefr_level");
        let count: i64 = row.get("card_count");
        existing_map.insert(
            (name.trim().to_lowercase(), level.trim().to_uppercase()),
            (id, count),
        );
    }

    let now = Utc::now();
    let seed = build_seed_data(now);

    let mut cards_by_seed_deck: HashMap<Uuid, Vec<Card>> = HashMap::new();
    for card in seed.cards {
        cards_by_seed_deck
            .entry(card.deck_id)
            .or_default()
            .push(card);
    }

    let mut decks_to_insert: Vec<Deck> = Vec::new();
    let mut cards_to_insert: Vec<Card> = Vec::new();

    for deck in seed.decks {
        let key = (
            deck.name.trim().to_lowercase(),
            deck.level.trim().to_uppercase(),
        );
        let deck_cards = cards_by_seed_deck.remove(&deck.id).unwrap_or_default();

        match existing_map.get(&key) {
            None => {
                decks_to_insert.push(deck);
                cards_to_insert.extend(deck_cards);
            }
            Some(&(existing_deck_id, card_count)) if card_count == 0 => {
                for mut c in deck_cards {
                    c.deck_id = existing_deck_id;
                    cards_to_insert.push(c);
                }
            }
            Some(_) => {
                // Already seeded with cards — preserve untouched!
            }
        }
    }

    let decks_added = decks_to_insert.len();
    let cards_added = cards_to_insert.len();

    if !decks_to_insert.is_empty() || !cards_to_insert.is_empty() {
        insert_seed_decks_and_cards(pool, user_id, &decks_to_insert, &cards_to_insert).await?;
    }

    let totals = sqlx::query(
        r#"
        SELECT
            (SELECT COUNT(*) FROM public.decks WHERE user_id = $1) AS deck_total,
            (SELECT COUNT(*) FROM public.cards WHERE user_id = $1) AS card_total
        "#,
    )
    .persistent(false)
    .bind(user_id)
    .fetch_one(pool)
    .await
    .map_err(|e| format!("seed_user_vocab_if_missing totals: {e}"))?;

    Ok(SeedReport {
        decks_added,
        cards_added,
        total_decks: totals.get::<i64, _>("deck_total").max(0) as usize,
        total_cards: totals.get::<i64, _>("card_total").max(0) as usize,
    })
}

/// Runs `seed_user_vocab_if_missing` for every registered user in `public.users`.
pub async fn seed_all_users_vocab(pool: &PgPool) -> Result<Vec<(String, SeedReport)>, String> {
    let users = queries::load_all_users(pool).await?;
    let mut reports = Vec::with_capacity(users.len());
    for user in users {
        let report = seed_user_vocab_if_missing(pool, user.id).await?;
        reports.push((user.username, report));
    }
    Ok(reports)
}

/// Imports a local `data/vocab_state.json` snapshot (including custom decks & SRS history)
/// into a specific user account in Supabase PostgreSQL.
pub async fn import_local_vocab_to_user(
    pool: &PgPool,
    username: &str,
    json_path: &str,
) -> Result<SeedReport, String> {
    let raw = fs::read_to_string(json_path)
        .map_err(|e| format!("Không thể đọc file {json_path}: {e}"))?;
    let snapshot: CacheSnapshot = serde_json::from_str(&raw)
        .map_err(|e| format!("File {json_path} không đúng định dạng snapshot: {e}"))?;

    let users = queries::load_all_users(pool).await?;
    let target = users
        .into_iter()
        .find(|u| u.username.eq_ignore_ascii_case(username.trim()))
        .ok_or_else(|| format!("Không tìm thấy user '{username}' trên Supabase."))?;

    let decks_added = snapshot.decks.len();
    let cards_added = snapshot.cards.len();
    queries::replace_all_vocab(
        pool,
        target.id,
        &snapshot.decks,
        &snapshot.cards,
        &snapshot.review_logs,
    )
    .await?;

    Ok(SeedReport {
        decks_added,
        cards_added,
        total_decks: decks_added,
        total_cards: cards_added,
    })
}

async fn insert_seed_decks_and_cards(
    pool: &PgPool,
    user_id: Uuid,
    decks: &[Deck],
    cards: &[Card],
) -> Result<(), String> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|e| format!("insert_seed begin: {e}"))?;

    if !decks.is_empty() {
        let ids: Vec<Uuid> = decks.iter().map(|d| d.id).collect();
        let uids: Vec<Uuid> = vec![user_id; decks.len()];
        let names: Vec<&str> = decks.iter().map(|d| d.name.as_str()).collect();
        let descs: Vec<&str> = decks.iter().map(|d| d.description.as_str()).collect();
        let colors: Vec<&str> = decks.iter().map(|d| d.accent_color.as_str()).collect();
        let cats: Vec<&str> = decks.iter().map(|d| d.category.as_str()).collect();
        let levels: Vec<&str> = decks.iter().map(|d| d.level.as_str()).collect();
        let customs: Vec<bool> = decks.iter().map(|d| d.is_custom).collect();
        let saveds: Vec<bool> = decks.iter().map(|d| d.is_saved).collect();
        let runs: Vec<i32> = decks.iter().map(|d| d.completed_runs as i32).collect();
        let createds: Vec<DateTime<Utc>> = decks.iter().map(|d| d.created_at).collect();

        sqlx::query(
            r#"
            INSERT INTO public.decks (
                id, user_id, name, description, accent_color, category, cefr_level,
                is_custom, is_saved, completed_runs, created_at
            )
            SELECT * FROM UNNEST(
                $1::uuid[], $2::uuid[], $3::text[], $4::text[], $5::text[],
                $6::text[], $7::text[], $8::bool[], $9::bool[], $10::int4[], $11::timestamptz[]
            )
            ON CONFLICT (id) DO NOTHING
            "#,
        )
        .persistent(false)
        .bind(&ids)
        .bind(&uids)
        .bind(&names)
        .bind(&descs)
        .bind(&colors)
        .bind(&cats)
        .bind(&levels)
        .bind(&customs)
        .bind(&saveds)
        .bind(&runs)
        .bind(&createds)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("insert_seed decks: {e}"))?;
    }

    for chunk in cards.chunks(250) {
        let ids: Vec<Uuid> = chunk.iter().map(|c| c.id).collect();
        let deck_ids: Vec<Uuid> = chunk.iter().map(|c| c.deck_id).collect();
        let uids: Vec<Uuid> = vec![user_id; chunk.len()];
        let words: Vec<&str> = chunk.iter().map(|c| c.word.as_str()).collect();
        let phonetics: Vec<&str> = chunk.iter().map(|c| c.phonetic.as_str()).collect();
        let poses: Vec<&str> = chunk.iter().map(|c| c.part_of_speech.as_str()).collect();
        let meanings: Vec<&str> = chunk.iter().map(|c| c.meaning.as_str()).collect();
        let examples: Vec<&str> = chunk.iter().map(|c| c.example.as_str()).collect();
        let ex_trans: Vec<&str> = chunk
            .iter()
            .map(|c| c.example_translation.as_str())
            .collect();
        let notes: Vec<&str> = chunk.iter().map(|c| c.notes.as_str()).collect();
        let reps: Vec<i32> = chunk.iter().map(|c| c.srs.repetitions as i32).collect();
        let ivls: Vec<i32> = chunk.iter().map(|c| c.srs.interval_days as i32).collect();
        let eases: Vec<f64> = chunk.iter().map(|c| c.srs.ease_factor).collect();
        let dues: Vec<DateTime<Utc>> = chunk.iter().map(|c| c.srs.due_at).collect();
        let lapses: Vec<i32> = chunk.iter().map(|c| c.srs.lapses as i32).collect();
        let statuses: Vec<&str> = chunk.iter().map(|c| c.srs.status.as_str()).collect();
        let createds: Vec<DateTime<Utc>> = chunk.iter().map(|c| c.created_at).collect();

        sqlx::query(
            r#"
            INSERT INTO public.cards (
                id, deck_id, user_id, word, phonetic, part_of_speech, meaning,
                example, example_translation, notes,
                srs_repetitions, srs_interval_days, srs_ease_factor,
                srs_due_at, srs_lapses, srs_status, created_at
            )
            SELECT * FROM UNNEST(
                $1::uuid[], $2::uuid[], $3::uuid[], $4::text[], $5::text[], $6::text[], $7::text[],
                $8::text[], $9::text[], $10::text[],
                $11::int4[], $12::int4[], $13::float8[],
                $14::timestamptz[], $15::int4[], $16::text[], $17::timestamptz[]
            )
            ON CONFLICT (id) DO NOTHING
            "#,
        )
        .persistent(false)
        .bind(&ids)
        .bind(&deck_ids)
        .bind(&uids)
        .bind(&words)
        .bind(&phonetics)
        .bind(&poses)
        .bind(&meanings)
        .bind(&examples)
        .bind(&ex_trans)
        .bind(&notes)
        .bind(&reps)
        .bind(&ivls)
        .bind(&eases)
        .bind(&dues)
        .bind(&lapses)
        .bind(&statuses)
        .bind(&createds)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("insert_seed cards: {e}"))?;
    }

    tx.commit()
        .await
        .map_err(|e| format!("insert_seed commit: {e}"))?;
    Ok(())
}
