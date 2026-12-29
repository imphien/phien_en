use std::collections::HashSet;

use chrono::{DateTime, Duration, Utc};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::domain::models::{
    Card, CardFilter, CardStatus, CreateCardInput, CreateDeckInput, DashboardStats, Deck,
    DeckFilter, DeckSummary, ReviewLog, ReviewOverviewStats, ReviewRating, ReviewWordItem,
    SrsState, UpdateCardInput,
};
use crate::domain::srs::apply_review;
use crate::error::AppError;

fn db_err(ctx: &str, err: sqlx::Error) -> AppError {
    AppError::Internal(format!("{ctx}: {err}"))
}

fn parse_status(raw: &str) -> CardStatus {
    match raw {
        "learning" => CardStatus::Learning,
        "review" => CardStatus::Review,
        "mastered" => CardStatus::Mastered,
        _ => CardStatus::New,
    }
}

fn status_str(status: CardStatus) -> &'static str {
    match status {
        CardStatus::New => "new",
        CardStatus::Learning => "learning",
        CardStatus::Review => "review",
        CardStatus::Mastered => "mastered",
    }
}

fn rating_str(rating: ReviewRating) -> &'static str {
    match rating {
        ReviewRating::Again => "again",
        ReviewRating::Hard => "hard",
        ReviewRating::Good => "good",
        ReviewRating::Easy => "easy",
    }
}

fn deck_from_row(r: &sqlx::postgres::PgRow) -> Deck {
    Deck {
        id: r.get("id"),
        name: r.get("name"),
        description: r.get("description"),
        accent_color: r.get("accent_color"),
        category: r.get("category"),
        level: r.get("cefr_level"),
        is_custom: r.get("is_custom"),
        is_saved: r.get("is_saved"),
        completed_runs: r.get::<i32, _>("completed_runs").max(0) as u32,
        created_at: r.get("created_at"),
    }
}

fn summary_from_row(r: &sqlx::postgres::PgRow) -> DeckSummary {
    let deck = deck_from_row(r);
    let total_cards = r.get::<i64, _>("total_cards").max(0) as usize;
    let due_cards = r.get::<i64, _>("due_cards").max(0) as usize;
    let new_cards = r.get::<i64, _>("new_cards").max(0) as usize;
    let learning_cards = r.get::<i64, _>("learning_cards").max(0) as usize;
    let mastered_cards = r.get::<i64, _>("mastered_cards").max(0) as usize;
    let learned = total_cards.saturating_sub(new_cards);
    let progress_percent = if total_cards == 0 {
        0
    } else {
        ((learned * 100) / total_cards).min(100) as u8
    };
    DeckSummary {
        deck,
        total_cards,
        due_cards,
        new_cards,
        learning_cards,
        mastered_cards,
        progress_percent,
    }
}

fn card_from_row(r: &sqlx::postgres::PgRow) -> Card {
    let status_raw: String = r.get("srs_status");
    Card {
        id: r.get("id"),
        deck_id: r.get("deck_id"),
        word: r.get("word"),
        phonetic: r.get("phonetic"),
        part_of_speech: r.get("part_of_speech"),
        meaning: r.get("meaning"),
        example: r.get("example"),
        example_translation: r.get("example_translation"),
        notes: r.get("notes"),
        srs: SrsState {
            repetitions: r.get::<i32, _>("srs_repetitions").max(0) as u32,
            interval_days: r.get::<i32, _>("srs_interval_days").max(0) as u32,
            ease_factor: r.get("srs_ease_factor"),
            due_at: r.get("srs_due_at"),
            lapses: r.get::<i32, _>("srs_lapses").max(0) as u32,
            status: parse_status(&status_raw),
        },
        created_at: r.get("created_at"),
    }
}

fn sanitize_accent_color(raw: &str) -> String {
    match raw.trim() {
        "emerald" | "amber" | "rose" | "sky" | "violet" | "indigo" => raw.trim().to_string(),
        _ => "indigo".to_string(),
    }
}

fn sanitize_level(raw: &str) -> String {
    match raw.trim().to_ascii_uppercase().as_str() {
        "A1" | "A2" | "B1" | "B2" | "C1" | "C2" => raw.trim().to_ascii_uppercase(),
        _ => String::new(),
    }
}

fn level_sort_rank(level: &str) -> u8 {
    match level.trim().to_ascii_uppercase().as_str() {
        "A1" => 1,
        "A2" => 2,
        "B1" => 3,
        "B2" => 4,
        "C1" => 5,
        "C2" => 6,
        _ => 9,
    }
}

pub async fn dashboard_stats(
    pool: &PgPool,
    user_id: Uuid,
    now: DateTime<Utc>,
) -> Result<DashboardStats, AppError> {
    let counts = sqlx::query(
        r#"
        SELECT
            (SELECT COUNT(*) FROM public.decks WHERE user_id = $1) AS total_decks,
            COUNT(*) AS total_cards,
            COUNT(*) FILTER (WHERE srs_status IN ('learning', 'review') AND srs_due_at <= $2) AS due_today,
            COUNT(*) FILTER (WHERE srs_status = 'mastered') AS mastered_cards
        FROM public.cards
        WHERE user_id = $1
        "#,
    )
    .persistent(false)
    .bind(user_id)
    .bind(now)
    .fetch_one(pool)
    .await
    .map_err(|e| db_err("dashboard_stats counts", e))?;

    let today_start = now
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .map(|dt| DateTime::<Utc>::from_naive_utc_and_offset(dt, Utc))
        .unwrap_or(now);

    let today_row = sqlx::query(
        r#"
        SELECT
            COUNT(*) AS reviewed_today,
            COUNT(*) FILTER (WHERE rating <> 'again') AS success_today
        FROM public.review_logs
        WHERE user_id = $1 AND reviewed_at >= $2
        "#,
    )
    .persistent(false)
    .bind(user_id)
    .bind(today_start)
    .fetch_one(pool)
    .await
    .map_err(|e| db_err("dashboard_stats today", e))?;

    let day_rows = sqlx::query(
        r#"
        SELECT DISTINCT (reviewed_at AT TIME ZONE 'UTC')::date AS review_day
        FROM public.review_logs
        WHERE user_id = $1 AND reviewed_at >= $2
        ORDER BY review_day DESC
        "#,
    )
    .persistent(false)
    .bind(user_id)
    .bind(now - Duration::days(365))
    .fetch_all(pool)
    .await
    .map_err(|e| db_err("dashboard_stats streak", e))?;

    let active_days: HashSet<chrono::NaiveDate> = day_rows
        .into_iter()
        .map(|r| r.get::<chrono::NaiveDate, _>("review_day"))
        .collect();

    let mut streak_days = 0u32;
    let mut cursor = now.date_naive();
    if !active_days.contains(&cursor) {
        cursor = cursor.pred_opt().unwrap_or(cursor);
    }
    while active_days.contains(&cursor) {
        streak_days += 1;
        match cursor.pred_opt() {
            Some(prev) => cursor = prev,
            None => break,
        }
    }

    let reviewed_today = today_row.get::<i64, _>("reviewed_today").max(0) as usize;
    let success_today = today_row.get::<i64, _>("success_today").max(0) as usize;
    let accuracy_today = if reviewed_today == 0 {
        100
    } else {
        ((success_today * 100) / reviewed_today) as u8
    };

    Ok(DashboardStats {
        total_decks: counts.get::<i64, _>("total_decks").max(0) as usize,
        total_cards: counts.get::<i64, _>("total_cards").max(0) as usize,
        due_today: counts.get::<i64, _>("due_today").max(0) as usize,
        reviewed_today,
        mastered_cards: counts.get::<i64, _>("mastered_cards").max(0) as usize,
        accuracy_today,
        streak_days,
    })
}

pub async fn review_overview_stats(
    pool: &PgPool,
    user_id: Uuid,
    now: DateTime<Utc>,
) -> Result<ReviewOverviewStats, AppError> {
    let row = sqlx::query(
        r#"
        SELECT
            COUNT(*) FILTER (WHERE srs_status <> 'new') AS studied_cards,
            COUNT(*) FILTER (WHERE srs_status IN ('learning', 'review') AND srs_due_at <= $2) AS due_now,
            COUNT(*) FILTER (WHERE srs_status IN ('learning', 'review') AND srs_due_at > $2) AS upcoming_review,
            COUNT(*) FILTER (WHERE srs_status = 'learning') AS learning_cards,
            COUNT(*) FILTER (WHERE srs_status = 'review') AS review_cards,
            COUNT(*) FILTER (WHERE srs_status = 'mastered') AS mastered_cards
        FROM public.cards
        WHERE user_id = $1
        "#,
    )
    .persistent(false)
    .bind(user_id)
    .bind(now)
    .fetch_one(pool)
    .await
    .map_err(|e| db_err("review_overview_stats cards", e))?;

    let log_row = sqlx::query(
        r#"
        SELECT
            COUNT(*) AS total_reviews,
            COUNT(*) FILTER (WHERE rating <> 'again') AS success_reviews
        FROM public.review_logs
        WHERE user_id = $1
        "#,
    )
    .persistent(false)
    .bind(user_id)
    .fetch_one(pool)
    .await
    .map_err(|e| db_err("review_overview_stats logs", e))?;

    let total_reviews = log_row.get::<i64, _>("total_reviews").max(0) as usize;
    let success_reviews = log_row.get::<i64, _>("success_reviews").max(0) as usize;
    let accuracy_overall = if total_reviews == 0 {
        100
    } else {
        ((success_reviews * 100) / total_reviews) as u8
    };

    Ok(ReviewOverviewStats {
        studied_cards: row.get::<i64, _>("studied_cards").max(0) as usize,
        due_now: row.get::<i64, _>("due_now").max(0) as usize,
        upcoming_review: row.get::<i64, _>("upcoming_review").max(0) as usize,
        learning_cards: row.get::<i64, _>("learning_cards").max(0) as usize,
        review_cards: row.get::<i64, _>("review_cards").max(0) as usize,
        mastered_cards: row.get::<i64, _>("mastered_cards").max(0) as usize,
        total_reviews,
        accuracy_overall,
    })
}

pub async fn list_my_decks(
    pool: &PgPool,
    user_id: Uuid,
    now: DateTime<Utc>,
) -> Result<Vec<DeckSummary>, AppError> {
    let rows = sqlx::query(
        r#"
        SELECT
            d.id, d.name, d.description, d.accent_color, d.category, d.cefr_level,
            d.is_custom, d.is_saved, d.completed_runs, d.created_at,
            COUNT(c.id) AS total_cards,
            COUNT(c.id) FILTER (WHERE c.srs_status IN ('learning', 'review') AND c.srs_due_at <= $2) AS due_cards,
            COUNT(c.id) FILTER (WHERE c.srs_status = 'new') AS new_cards,
            COUNT(c.id) FILTER (WHERE c.srs_status = 'learning') AS learning_cards,
            COUNT(c.id) FILTER (WHERE c.srs_status = 'mastered') AS mastered_cards
        FROM public.decks d
        LEFT JOIN public.cards c ON c.deck_id = d.id
        WHERE d.user_id = $1 AND (d.is_custom = TRUE OR d.is_saved = TRUE)
        GROUP BY d.id
        ORDER BY d.is_custom DESC, d.created_at DESC
        "#,
    )
    .persistent(false)
    .bind(user_id)
    .bind(now)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err("list_my_decks", e))?;

    Ok(rows.iter().map(summary_from_row).collect())
}

pub async fn list_library_decks(
    pool: &PgPool,
    user_id: Uuid,
    filter: &DeckFilter,
    now: DateTime<Utc>,
) -> Result<Vec<DeckSummary>, AppError> {
    let q = filter.query.trim().to_lowercase();
    let cat = filter.category.trim().to_string();
    let lvl = filter.level.trim().to_ascii_uppercase();
    let pattern = format!("%{q}%");

    let rows = sqlx::query(
        r#"
        SELECT
            d.id, d.name, d.description, d.accent_color, d.category, d.cefr_level,
            d.is_custom, d.is_saved, d.completed_runs, d.created_at,
            COUNT(c.id) AS total_cards,
            COUNT(c.id) FILTER (WHERE c.srs_status IN ('learning', 'review') AND c.srs_due_at <= $2) AS due_cards,
            COUNT(c.id) FILTER (WHERE c.srs_status = 'new') AS new_cards,
            COUNT(c.id) FILTER (WHERE c.srs_status = 'learning') AS learning_cards,
            COUNT(c.id) FILTER (WHERE c.srs_status = 'mastered') AS mastered_cards
        FROM public.decks d
        LEFT JOIN public.cards c ON c.deck_id = d.id
        WHERE d.user_id = $1
          AND d.is_custom = FALSE
          AND ($3 = '' OR LOWER(d.category) = LOWER($3))
          AND ($4 = '' OR UPPER(d.cefr_level) = $4)
          AND (
              $5 = ''
              OR LOWER(d.name) LIKE $6
              OR LOWER(d.description) LIKE $6
              OR LOWER(d.category) LIKE $6
              OR LOWER(d.cefr_level) LIKE $6
              OR EXISTS (
                  SELECT 1 FROM public.cards sc
                  WHERE sc.deck_id = d.id
                    AND (LOWER(sc.word) LIKE $6 OR LOWER(sc.meaning) LIKE $6)
              )
          )
        GROUP BY d.id
        "#,
    )
    .persistent(false)
    .bind(user_id)
    .bind(now)
    .bind(&cat)
    .bind(&lvl)
    .bind(&q)
    .bind(&pattern)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err("list_library_decks", e))?;

    let mut summaries: Vec<DeckSummary> = rows.iter().map(summary_from_row).collect();
    summaries.sort_by(|a, b| {
        level_sort_rank(&a.deck.level)
            .cmp(&level_sort_rank(&b.deck.level))
            .then_with(|| a.deck.created_at.cmp(&b.deck.created_at))
    });
    Ok(summaries)
}

pub async fn list_categories(pool: &PgPool, user_id: Uuid) -> Result<Vec<String>, AppError> {
    let rows = sqlx::query(
        r#"
        SELECT DISTINCT category
        FROM public.decks
        WHERE user_id = $1 AND category <> ''
        ORDER BY category ASC
        "#,
    )
    .persistent(false)
    .bind(user_id)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err("list_categories", e))?;

    Ok(rows.into_iter().map(|r| r.get("category")).collect())
}

pub async fn list_custom_decks(pool: &PgPool, user_id: Uuid) -> Result<Vec<Deck>, AppError> {
    let rows = sqlx::query(
        r#"
        SELECT id, name, description, accent_color, category, cefr_level,
               is_custom, is_saved, completed_runs, created_at
        FROM public.decks
        WHERE user_id = $1 AND is_custom = TRUE
        ORDER BY created_at DESC
        "#,
    )
    .persistent(false)
    .bind(user_id)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err("list_custom_decks", e))?;

    Ok(rows.iter().map(deck_from_row).collect())
}

pub async fn get_deck(pool: &PgPool, user_id: Uuid, deck_id: Uuid) -> Result<Deck, AppError> {
    let row = sqlx::query(
        r#"
        SELECT id, name, description, accent_color, category, cefr_level,
               is_custom, is_saved, completed_runs, created_at
        FROM public.decks
        WHERE id = $1 AND user_id = $2
        "#,
    )
    .persistent(false)
    .bind(deck_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| db_err("get_deck", e))?;

    row.as_ref()
        .map(deck_from_row)
        .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy bộ từ {deck_id}")))
}

pub async fn get_deck_summary(
    pool: &PgPool,
    user_id: Uuid,
    deck_id: Uuid,
    now: DateTime<Utc>,
) -> Result<DeckSummary, AppError> {
    let row = sqlx::query(
        r#"
        SELECT
            d.id, d.name, d.description, d.accent_color, d.category, d.cefr_level,
            d.is_custom, d.is_saved, d.completed_runs, d.created_at,
            COUNT(c.id) AS total_cards,
            COUNT(c.id) FILTER (WHERE c.srs_status IN ('learning', 'review') AND c.srs_due_at <= $3) AS due_cards,
            COUNT(c.id) FILTER (WHERE c.srs_status = 'new') AS new_cards,
            COUNT(c.id) FILTER (WHERE c.srs_status = 'learning') AS learning_cards,
            COUNT(c.id) FILTER (WHERE c.srs_status = 'mastered') AS mastered_cards
        FROM public.decks d
        LEFT JOIN public.cards c ON c.deck_id = d.id
        WHERE d.id = $1 AND d.user_id = $2
        GROUP BY d.id
        "#,
    )
    .persistent(false)
    .bind(deck_id)
    .bind(user_id)
    .bind(now)
    .fetch_optional(pool)
    .await
    .map_err(|e| db_err("get_deck_summary", e))?;

    row.as_ref()
        .map(summary_from_row)
        .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy bộ từ {deck_id}")))
}

pub async fn create_deck(
    pool: &PgPool,
    user_id: Uuid,
    input: CreateDeckInput,
) -> Result<DeckSummary, AppError> {
    let name = input.name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::BadRequest(
            "Tên bộ từ không được để trống.".to_string(),
        ));
    }

    let category = if input.category.trim().is_empty() {
        "Cá nhân".to_string()
    } else {
        input.category.trim().to_string()
    };

    let deck = Deck {
        id: Uuid::new_v4(),
        name,
        description: input.description.trim().to_string(),
        accent_color: sanitize_accent_color(&input.accent_color),
        category,
        level: sanitize_level(&input.level),
        is_custom: true,
        is_saved: true,
        completed_runs: 0,
        created_at: Utc::now(),
    };

    sqlx::query(
        r#"
        INSERT INTO public.decks (
            id, user_id, name, description, accent_color, category, cefr_level,
            is_custom, is_saved, completed_runs, created_at
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
        "#,
    )
    .persistent(false)
    .bind(deck.id)
    .bind(user_id)
    .bind(&deck.name)
    .bind(&deck.description)
    .bind(&deck.accent_color)
    .bind(&deck.category)
    .bind(&deck.level)
    .bind(deck.is_custom)
    .bind(deck.is_saved)
    .bind(deck.completed_runs as i32)
    .bind(deck.created_at)
    .execute(pool)
    .await
    .map_err(|e| db_err("create_deck", e))?;

    Ok(DeckSummary {
        deck,
        total_cards: 0,
        due_cards: 0,
        new_cards: 0,
        learning_cards: 0,
        mastered_cards: 0,
        progress_percent: 0,
    })
}

pub async fn delete_deck(pool: &PgPool, user_id: Uuid, deck_id: Uuid) -> Result<(), AppError> {
    let res = sqlx::query("DELETE FROM public.decks WHERE id = $1 AND user_id = $2")
        .persistent(false)
        .bind(deck_id)
        .bind(user_id)
        .execute(pool)
        .await
        .map_err(|e| db_err("delete_deck", e))?;

    if res.rows_affected() == 0 {
        return Err(AppError::NotFound(format!(
            "Không tìm thấy bộ từ {deck_id}"
        )));
    }
    Ok(())
}

pub async fn toggle_save_deck(
    pool: &PgPool,
    user_id: Uuid,
    deck_id: Uuid,
    now: DateTime<Utc>,
) -> Result<DeckSummary, AppError> {
    let res = sqlx::query(
        r#"
        UPDATE public.decks
        SET is_saved = NOT is_saved
        WHERE id = $1 AND user_id = $2
        "#,
    )
    .persistent(false)
    .bind(deck_id)
    .bind(user_id)
    .execute(pool)
    .await
    .map_err(|e| db_err("toggle_save_deck", e))?;

    if res.rows_affected() == 0 {
        return Err(AppError::NotFound(format!(
            "Không tìm thấy bộ từ {deck_id}"
        )));
    }

    get_deck_summary(pool, user_id, deck_id, now).await
}

pub async fn increment_deck_completed_runs(
    pool: &PgPool,
    user_id: Uuid,
    deck_id: Uuid,
) -> Result<u32, AppError> {
    let row = sqlx::query(
        r#"
        UPDATE public.decks
        SET completed_runs = completed_runs + 1
        WHERE id = $1 AND user_id = $2
        RETURNING completed_runs
        "#,
    )
    .persistent(false)
    .bind(deck_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| db_err("increment_deck_completed_runs", e))?;

    row.map(|r| r.get::<i32, _>("completed_runs").max(0) as u32)
        .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy bộ từ {deck_id}")))
}

pub async fn list_cards(
    pool: &PgPool,
    user_id: Uuid,
    deck_id: Uuid,
    filter: &CardFilter,
) -> Result<Vec<Card>, AppError> {
    // Ensure deck belongs to user
    get_deck(pool, user_id, deck_id).await?;

    let q = filter.query.trim().to_lowercase();
    let pattern = format!("%{q}%");
    let status_filter = filter.status.map(status_str).unwrap_or("");

    let rows = sqlx::query(
        r#"
        SELECT id, deck_id, word, phonetic, part_of_speech, meaning,
               example, example_translation, notes,
               srs_repetitions, srs_interval_days, srs_ease_factor,
               srs_due_at, srs_lapses, srs_status, created_at
        FROM public.cards
        WHERE deck_id = $1
          AND user_id = $2
          AND ($3 = '' OR srs_status = $3)
          AND (
              $4 = ''
              OR LOWER(word) LIKE $5
              OR LOWER(meaning) LIKE $5
              OR LOWER(example) LIKE $5
              OR LOWER(notes) LIKE $5
          )
        ORDER BY created_at DESC
        "#,
    )
    .persistent(false)
    .bind(deck_id)
    .bind(user_id)
    .bind(status_filter)
    .bind(&q)
    .bind(&pattern)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err("list_cards", e))?;

    Ok(rows.iter().map(card_from_row).collect())
}

pub async fn get_card(pool: &PgPool, user_id: Uuid, card_id: Uuid) -> Result<Card, AppError> {
    let row = sqlx::query(
        r#"
        SELECT id, deck_id, word, phonetic, part_of_speech, meaning,
               example, example_translation, notes,
               srs_repetitions, srs_interval_days, srs_ease_factor,
               srs_due_at, srs_lapses, srs_status, created_at
        FROM public.cards
        WHERE id = $1 AND user_id = $2
        "#,
    )
    .persistent(false)
    .bind(card_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| db_err("get_card", e))?;

    row.as_ref()
        .map(card_from_row)
        .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy thẻ từ {card_id}")))
}

pub async fn create_card(
    pool: &PgPool,
    user_id: Uuid,
    input: CreateCardInput,
) -> Result<Card, AppError> {
    get_deck(pool, user_id, input.deck_id).await?;

    let word = input.word.trim().to_string();
    let meaning = input.meaning.trim().to_string();
    if word.is_empty() || meaning.is_empty() {
        return Err(AppError::BadRequest(
            "Từ tiếng Anh và nghĩa tiếng Việt không được để trống.".to_string(),
        ));
    }

    let now = Utc::now();
    let card = Card {
        id: Uuid::new_v4(),
        deck_id: input.deck_id,
        word,
        phonetic: input.phonetic.trim().to_string(),
        part_of_speech: if input.part_of_speech.trim().is_empty() {
            "noun".to_string()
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

    sqlx::query(
        r#"
        INSERT INTO public.cards (
            id, deck_id, user_id, word, phonetic, part_of_speech, meaning,
            example, example_translation, notes,
            srs_repetitions, srs_interval_days, srs_ease_factor,
            srs_due_at, srs_lapses, srs_status, created_at
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)
        "#,
    )
    .persistent(false)
    .bind(card.id)
    .bind(card.deck_id)
    .bind(user_id)
    .bind(&card.word)
    .bind(&card.phonetic)
    .bind(&card.part_of_speech)
    .bind(&card.meaning)
    .bind(&card.example)
    .bind(&card.example_translation)
    .bind(&card.notes)
    .bind(card.srs.repetitions as i32)
    .bind(card.srs.interval_days as i32)
    .bind(card.srs.ease_factor)
    .bind(card.srs.due_at)
    .bind(card.srs.lapses as i32)
    .bind(status_str(card.srs.status))
    .bind(card.created_at)
    .execute(pool)
    .await
    .map_err(|e| db_err("create_card", e))?;

    Ok(card)
}

pub async fn update_card(
    pool: &PgPool,
    user_id: Uuid,
    card_id: Uuid,
    input: UpdateCardInput,
) -> Result<Card, AppError> {
    let word = input.word.trim().to_string();
    let meaning = input.meaning.trim().to_string();
    if word.is_empty() || meaning.is_empty() {
        return Err(AppError::BadRequest(
            "Từ tiếng Anh và nghĩa tiếng Việt không được để trống.".to_string(),
        ));
    }

    let pos = if input.part_of_speech.trim().is_empty() {
        "noun".to_string()
    } else {
        input.part_of_speech.trim().to_string()
    };

    let row = sqlx::query(
        r#"
        UPDATE public.cards
        SET word = $3,
            phonetic = $4,
            part_of_speech = $5,
            meaning = $6,
            example = $7,
            example_translation = $8,
            notes = $9
        WHERE id = $1 AND user_id = $2
        RETURNING id, deck_id, word, phonetic, part_of_speech, meaning,
                  example, example_translation, notes,
                  srs_repetitions, srs_interval_days, srs_ease_factor,
                  srs_due_at, srs_lapses, srs_status, created_at
        "#,
    )
    .persistent(false)
    .bind(card_id)
    .bind(user_id)
    .bind(&word)
    .bind(input.phonetic.trim())
    .bind(&pos)
    .bind(&meaning)
    .bind(input.example.trim())
    .bind(input.example_translation.trim())
    .bind(input.notes.trim())
    .fetch_optional(pool)
    .await
    .map_err(|e| db_err("update_card", e))?;

    row.as_ref()
        .map(card_from_row)
        .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy thẻ từ {card_id}")))
}

pub async fn delete_card(pool: &PgPool, user_id: Uuid, card_id: Uuid) -> Result<(), AppError> {
    let res = sqlx::query("DELETE FROM public.cards WHERE id = $1 AND user_id = $2")
        .persistent(false)
        .bind(card_id)
        .bind(user_id)
        .execute(pool)
        .await
        .map_err(|e| db_err("delete_card", e))?;

    if res.rows_affected() == 0 {
        return Err(AppError::NotFound(format!(
            "Không tìm thấy thẻ từ {card_id}"
        )));
    }
    Ok(())
}

pub async fn reset_card_progress(
    pool: &PgPool,
    user_id: Uuid,
    card_id: Uuid,
    now: DateTime<Utc>,
) -> Result<Card, AppError> {
    let fresh = SrsState::new_card(now);
    let row = sqlx::query(
        r#"
        UPDATE public.cards
        SET srs_repetitions = $3,
            srs_interval_days = $4,
            srs_ease_factor = $5,
            srs_due_at = $6,
            srs_lapses = $7,
            srs_status = $8
        WHERE id = $1 AND user_id = $2
        RETURNING id, deck_id, word, phonetic, part_of_speech, meaning,
                  example, example_translation, notes,
                  srs_repetitions, srs_interval_days, srs_ease_factor,
                  srs_due_at, srs_lapses, srs_status, created_at
        "#,
    )
    .persistent(false)
    .bind(card_id)
    .bind(user_id)
    .bind(fresh.repetitions as i32)
    .bind(fresh.interval_days as i32)
    .bind(fresh.ease_factor)
    .bind(fresh.due_at)
    .bind(fresh.lapses as i32)
    .bind(status_str(fresh.status))
    .fetch_optional(pool)
    .await
    .map_err(|e| db_err("reset_card_progress", e))?;

    row.as_ref()
        .map(card_from_row)
        .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy thẻ từ {card_id}")))
}

pub async fn study_queue(
    pool: &PgPool,
    user_id: Uuid,
    deck_id: Option<Uuid>,
    cram: bool,
    exclude_ids: &[Uuid],
    now: DateTime<Utc>,
) -> Result<Vec<Card>, AppError> {
    let rows = if let Some(did) = deck_id {
        // Studying a specific deck walks cleanly through every card from first to last
        sqlx::query(
            r#"
            SELECT id, deck_id, word, phonetic, part_of_speech, meaning,
                   example, example_translation, notes,
                   srs_repetitions, srs_interval_days, srs_ease_factor,
                   srs_due_at, srs_lapses, srs_status, created_at
            FROM public.cards
            WHERE user_id = $1
              AND deck_id = $2
              AND NOT (id = ANY($3::uuid[]))
            ORDER BY created_at ASC, word ASC
            "#,
        )
        .persistent(false)
        .bind(user_id)
        .bind(did)
        .bind(exclude_ids)
        .fetch_all(pool)
        .await
        .map_err(|e| db_err("study_queue deck", e))?
    } else if cram {
        // Review all non-mastered studied cards regardless of due_at
        sqlx::query(
            r#"
            SELECT id, deck_id, word, phonetic, part_of_speech, meaning,
                   example, example_translation, notes,
                   srs_repetitions, srs_interval_days, srs_ease_factor,
                   srs_due_at, srs_lapses, srs_status, created_at
            FROM public.cards
            WHERE user_id = $1
              AND srs_status IN ('learning', 'review')
              AND NOT (id = ANY($2::uuid[]))
            ORDER BY srs_due_at ASC, created_at ASC
            "#,
        )
        .persistent(false)
        .bind(user_id)
        .bind(exclude_ids)
        .fetch_all(pool)
        .await
        .map_err(|e| db_err("study_queue cram", e))?
    } else {
        // Review due non-mastered studied cards
        sqlx::query(
            r#"
            SELECT id, deck_id, word, phonetic, part_of_speech, meaning,
                   example, example_translation, notes,
                   srs_repetitions, srs_interval_days, srs_ease_factor,
                   srs_due_at, srs_lapses, srs_status, created_at
            FROM public.cards
            WHERE user_id = $1
              AND srs_status IN ('learning', 'review')
              AND srs_due_at <= $2
              AND NOT (id = ANY($3::uuid[]))
            ORDER BY srs_due_at ASC, created_at ASC
            "#,
        )
        .persistent(false)
        .bind(user_id)
        .bind(now)
        .bind(exclude_ids)
        .fetch_all(pool)
        .await
        .map_err(|e| db_err("study_queue due", e))?
    };

    Ok(rows.iter().map(card_from_row).collect())
}

pub async fn submit_review(
    pool: &PgPool,
    user_id: Uuid,
    card_id: Uuid,
    rating: ReviewRating,
    now: DateTime<Utc>,
) -> Result<(Card, ReviewLog), AppError> {
    let mut card = get_card(pool, user_id, card_id).await?;
    let previous_interval = card.srs.interval_days;
    let updated_srs = apply_review(&card.srs, rating, now);
    let new_interval = updated_srs.interval_days;
    card.srs = updated_srs;

    let log = ReviewLog {
        id: Uuid::new_v4(),
        card_id,
        deck_id: card.deck_id,
        rating,
        reviewed_at: now,
        previous_interval,
        new_interval,
    };

    let mut tx = pool.begin().await.map_err(|e| db_err("submit_review begin", e))?;

    sqlx::query(
        r#"
        UPDATE public.cards
        SET srs_repetitions = $3,
            srs_interval_days = $4,
            srs_ease_factor = $5,
            srs_due_at = $6,
            srs_lapses = $7,
            srs_status = $8
        WHERE id = $1 AND user_id = $2
        "#,
    )
    .persistent(false)
    .bind(card.id)
    .bind(user_id)
    .bind(card.srs.repetitions as i32)
    .bind(card.srs.interval_days as i32)
    .bind(card.srs.ease_factor)
    .bind(card.srs.due_at)
    .bind(card.srs.lapses as i32)
    .bind(status_str(card.srs.status))
    .execute(&mut *tx)
    .await
    .map_err(|e| db_err("submit_review update card", e))?;

    sqlx::query(
        r#"
        INSERT INTO public.review_logs (
            id, user_id, card_id, deck_id, rating,
            previous_interval, new_interval, reviewed_at
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
        "#,
    )
    .persistent(false)
    .bind(log.id)
    .bind(user_id)
    .bind(log.card_id)
    .bind(log.deck_id)
    .bind(rating_str(log.rating))
    .bind(log.previous_interval as i32)
    .bind(log.new_interval as i32)
    .bind(log.reviewed_at)
    .execute(&mut *tx)
    .await
    .map_err(|e| db_err("submit_review insert log", e))?;

    tx.commit()
        .await
        .map_err(|e| db_err("submit_review commit", e))?;

    Ok((card, log))
}

pub async fn mark_card_mastered(
    pool: &PgPool,
    user_id: Uuid,
    card_id: Uuid,
    now: DateTime<Utc>,
) -> Result<(Card, ReviewLog), AppError> {
    let mut card = get_card(pool, user_id, card_id).await?;
    let previous_interval = card.srs.interval_days;
    let new_interval = card.srs.interval_days.max(30);
    card.srs.repetitions = card.srs.repetitions.max(4);
    card.srs.interval_days = new_interval;
    card.srs.ease_factor = card.srs.ease_factor.max(2.6);
    card.srs.due_at = now + Duration::days(new_interval as i64);
    card.srs.status = CardStatus::Mastered;

    let log = ReviewLog {
        id: Uuid::new_v4(),
        card_id,
        deck_id: card.deck_id,
        rating: ReviewRating::Easy,
        reviewed_at: now,
        previous_interval,
        new_interval,
    };

    let mut tx = pool
        .begin()
        .await
        .map_err(|e| db_err("mark_card_mastered begin", e))?;

    sqlx::query(
        r#"
        UPDATE public.cards
        SET srs_repetitions = $3,
            srs_interval_days = $4,
            srs_ease_factor = $5,
            srs_due_at = $6,
            srs_status = 'mastered'
        WHERE id = $1 AND user_id = $2
        "#,
    )
    .persistent(false)
    .bind(card.id)
    .bind(user_id)
    .bind(card.srs.repetitions as i32)
    .bind(card.srs.interval_days as i32)
    .bind(card.srs.ease_factor)
    .bind(card.srs.due_at)
    .execute(&mut *tx)
    .await
    .map_err(|e| db_err("mark_card_mastered update card", e))?;

    sqlx::query(
        r#"
        INSERT INTO public.review_logs (
            id, user_id, card_id, deck_id, rating,
            previous_interval, new_interval, reviewed_at
        )
        VALUES ($1, $2, $3, $4, 'easy', $5, $6, $7)
        "#,
    )
    .persistent(false)
    .bind(log.id)
    .bind(user_id)
    .bind(log.card_id)
    .bind(log.deck_id)
    .bind(log.previous_interval as i32)
    .bind(log.new_interval as i32)
    .bind(log.reviewed_at)
    .execute(&mut *tx)
    .await
    .map_err(|e| db_err("mark_card_mastered insert log", e))?;

    tx.commit()
        .await
        .map_err(|e| db_err("mark_card_mastered commit", e))?;

    Ok((card, log))
}

pub async fn list_review_words(
    pool: &PgPool,
    user_id: Uuid,
    filter: &str,
    now: DateTime<Utc>,
) -> Result<Vec<ReviewWordItem>, AppError> {
    let f = filter.trim().to_ascii_lowercase();
    let rows = sqlx::query(
        r#"
        SELECT c.id, c.deck_id, c.word, c.phonetic, c.part_of_speech, c.meaning,
               c.example, c.example_translation, c.notes,
               c.srs_repetitions, c.srs_interval_days, c.srs_ease_factor,
               c.srs_due_at, c.srs_lapses, c.srs_status, c.created_at,
               d.name AS deck_name
        FROM public.cards c
        JOIN public.decks d ON d.id = c.deck_id
        WHERE c.user_id = $1
          AND c.srs_status <> 'new'
          AND (
              ($2 = 'due' AND c.srs_status IN ('learning', 'review') AND c.srs_due_at <= $3)
              OR ($2 = 'upcoming' AND c.srs_status IN ('learning', 'review') AND c.srs_due_at > $3)
              OR ($2 = 'learning' AND c.srs_status = 'learning')
              OR ($2 = 'review' AND c.srs_status = 'review')
              OR ($2 = 'mastered' AND c.srs_status = 'mastered')
              OR ($2 = 'all_studied')
              OR ($2 NOT IN ('due', 'upcoming', 'learning', 'review', 'mastered', 'all_studied')
                  AND c.srs_status IN ('learning', 'review'))
          )
        ORDER BY c.srs_due_at ASC, c.word ASC
        "#,
    )
    .persistent(false)
    .bind(user_id)
    .bind(&f)
    .bind(now)
    .fetch_all(pool)
    .await
    .map_err(|e| db_err("list_review_words", e))?;

    Ok(rows
        .iter()
        .map(|r| {
            let card = card_from_row(r);
            let deck_name: String = r.get("deck_name");
            let is_due_now = card.srs.status != CardStatus::Mastered && card.srs.is_due(now);
            let due_label = card.srs.due_label(now);
            ReviewWordItem {
                card,
                deck_name,
                is_due_now,
                due_label,
            }
        })
        .collect())
}

pub async fn add_card_to_my_deck(
    pool: &PgPool,
    user_id: Uuid,
    card_id: Uuid,
    target_deck_id: Option<Uuid>,
) -> Result<(Deck, bool), AppError> {
    let source = get_card(pool, user_id, card_id).await?;

    let target_deck = match target_deck_id {
        Some(did) => get_deck(pool, user_id, did).await?,
        None => {
            let custom = list_custom_decks(pool, user_id).await?;
            if let Some(found) = custom.into_iter().find(|d| d.name == "Từ vựng của tôi") {
                found
            } else {
                create_deck(
                    pool,
                    user_id,
                    CreateDeckInput {
                        name: "Từ vựng của tôi".to_string(),
                        description: "Các từ vựng đã lưu lại trong lúc ôn tập.".to_string(),
                        accent_color: "emerald".to_string(),
                        category: "Cá nhân".to_string(),
                        level: String::new(),
                    },
                )
                .await?
                .deck
            }
        }
    };

    let dup_exists: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS(
            SELECT 1 FROM public.cards
            WHERE deck_id = $1 AND user_id = $2 AND LOWER(TRIM(word)) = LOWER(TRIM($3))
        )
        "#,
    )
    .persistent(false)
    .bind(target_deck.id)
    .bind(user_id)
    .bind(&source.word)
    .fetch_one(pool)
    .await
    .map_err(|e| db_err("add_card_to_my_deck dup check", e))?;

    if dup_exists {
        return Ok((target_deck, false));
    }

    create_card(
        pool,
        user_id,
        CreateCardInput {
            deck_id: target_deck.id,
            word: source.word,
            phonetic: source.phonetic,
            part_of_speech: source.part_of_speech,
            meaning: source.meaning,
            example: source.example,
            example_translation: source.example_translation,
            notes: source.notes,
        },
    )
    .await?;

    Ok((target_deck, true))
}
