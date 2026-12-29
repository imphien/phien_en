use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::auth::UserAccount;
use crate::domain::models::{Card, Deck, ReviewLog, ReviewRating};
use crate::listening::{ListeningLesson, ListeningSegment};
use crate::reading::{
    ReadingExplanation, ReadingPassage, ReadingQuestion, ReadingQuestionGroup,
};
use crate::speaking::{SpeakingCorrection, SpeakingMessage, SpeakingSession, SpeakingSuggestion};
use crate::writing::{WritingEvaluation, WritingItem, WritingLesson};

// =============================================================================
// 1. USERS
// =============================================================================

pub async fn load_all_users(pool: &PgPool) -> Result<Vec<UserAccount>, String> {
    let rows = sqlx::query(
        r#"
        SELECT id, username, display_name, password_hash, created_at
        FROM public.users
        ORDER BY created_at ASC
        "#,
    )
        .persistent(false)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("load_all_users: {e}"))?;

    Ok(rows
        .into_iter()
        .map(|r| UserAccount {
            id: r.get("id"),
            username: r.get("username"),
            display_name: r.get("display_name"),
            password_hash: r.get("password_hash"),
            created_at: r.get("created_at"),
        })
        .collect())
}

pub async fn insert_user(pool: &PgPool, user: &UserAccount) -> Result<(), String> {
    sqlx::query(
        r#"
        INSERT INTO public.users (id, username, display_name, password_hash, created_at)
        VALUES ($1, $2, $3, $4, $5)
        "#,
    )
        .persistent(false)
    .bind(user.id)
    .bind(&user.username)
    .bind(&user.display_name)
    .bind(&user.password_hash)
    .bind(user.created_at)
    .execute(pool)
    .await
    .map_err(|e| format!("insert_user: {e}"))?;
    Ok(())
}

pub async fn find_user_by_username(
    pool: &PgPool,
    username: &str,
) -> Result<Option<UserAccount>, String> {
    let row = sqlx::query(
        r#"
        SELECT id, username, display_name, password_hash, created_at
        FROM public.users
        WHERE LOWER(username) = LOWER($1)
        LIMIT 1
        "#,
    )
    .persistent(false)
    .bind(username)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("find_user_by_username: {e}"))?;

    Ok(row.map(|r| UserAccount {
        id: r.get("id"),
        username: r.get("username"),
        display_name: r.get("display_name"),
        password_hash: r.get("password_hash"),
        created_at: r.get("created_at"),
    }))
}

pub async fn find_user_by_id(pool: &PgPool, user_id: Uuid) -> Result<Option<UserAccount>, String> {
    let row = sqlx::query(
        r#"
        SELECT id, username, display_name, password_hash, created_at
        FROM public.users
        WHERE id = $1
        LIMIT 1
        "#,
    )
    .persistent(false)
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("find_user_by_id: {e}"))?;

    Ok(row.map(|r| UserAccount {
        id: r.get("id"),
        username: r.get("username"),
        display_name: r.get("display_name"),
        password_hash: r.get("password_hash"),
        created_at: r.get("created_at"),
    }))
}

pub async fn count_users(pool: &PgPool) -> Result<usize, String> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM public.users")
        .persistent(false)
        .fetch_one(pool)
        .await
        .map_err(|e| format!("count_users: {e}"))?;
    Ok(count.max(0) as usize)
}

// =============================================================================
// 2. VOCABULARY & SRS (Bulk Import Helper; CRUD lives in `db::vocab`)
// =============================================================================

/// Bulk-replaces a user's vocabulary decks, cards (1,390+ rows via UNNEST), and review logs
/// in a single fast atomic transaction (used by CLI `--import-local` seeder).
pub async fn replace_all_vocab(
    pool: &PgPool,
    user_id: Uuid,
    decks: &[Deck],
    cards: &[Card],
    review_logs: &[ReviewLog],
) -> Result<(), String> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|e| format!("replace_all_vocab begin: {e}"))?;

    sqlx::query("DELETE FROM public.decks WHERE user_id = $1")
        .persistent(false)
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("replace_all_vocab delete decks: {e}"))?;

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
        .map_err(|e| format!("replace_all_vocab insert decks: {e}"))?;
    }

    // Bulk insert cards in chunks of 500 via UNNEST for blazing fast seed performance
    for chunk in cards.chunks(500) {
        let ids: Vec<Uuid> = chunk.iter().map(|c| c.id).collect();
        let deck_ids: Vec<Uuid> = chunk.iter().map(|c| c.deck_id).collect();
        let uids: Vec<Uuid> = vec![user_id; chunk.len()];
        let words: Vec<&str> = chunk.iter().map(|c| c.word.as_str()).collect();
        let phonetics: Vec<&str> = chunk.iter().map(|c| c.phonetic.as_str()).collect();
        let poses: Vec<&str> = chunk.iter().map(|c| c.part_of_speech.as_str()).collect();
        let meanings: Vec<&str> = chunk.iter().map(|c| c.meaning.as_str()).collect();
        let examples: Vec<&str> = chunk.iter().map(|c| c.example.as_str()).collect();
        let ex_trans: Vec<&str> = chunk.iter().map(|c| c.example_translation.as_str()).collect();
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
        .map_err(|e| format!("replace_all_vocab insert cards: {e}"))?;
    }

    if !review_logs.is_empty() {
        let ids: Vec<Uuid> = review_logs.iter().map(|l| l.id).collect();
        let uids: Vec<Uuid> = vec![user_id; review_logs.len()];
        let card_ids: Vec<Uuid> = review_logs.iter().map(|l| l.card_id).collect();
        let deck_ids: Vec<Uuid> = review_logs.iter().map(|l| l.deck_id).collect();
        let ratings: Vec<&str> = review_logs
            .iter()
            .map(|l| match l.rating {
                ReviewRating::Again => "again",
                ReviewRating::Hard => "hard",
                ReviewRating::Good => "good",
                ReviewRating::Easy => "easy",
            })
            .collect();
        let prevs: Vec<i32> = review_logs
            .iter()
            .map(|l| l.previous_interval as i32)
            .collect();
        let news: Vec<i32> = review_logs.iter().map(|l| l.new_interval as i32).collect();
        let ats: Vec<DateTime<Utc>> = review_logs.iter().map(|l| l.reviewed_at).collect();

        sqlx::query(
            r#"
            INSERT INTO public.review_logs (
                id, user_id, card_id, deck_id, rating,
                previous_interval, new_interval, reviewed_at
            )
            SELECT * FROM UNNEST(
                $1::uuid[], $2::uuid[], $3::uuid[], $4::uuid[], $5::text[],
                $6::int4[], $7::int4[], $8::timestamptz[]
            )
            "#,
        )
        .persistent(false)
        .bind(&ids)
        .bind(&uids)
        .bind(&card_ids)
        .bind(&deck_ids)
        .bind(&ratings)
        .bind(&prevs)
        .bind(&news)
        .bind(&ats)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("replace_all_vocab insert review_logs: {e}"))?;
    }

    tx.commit()
        .await
        .map_err(|e| format!("replace_all_vocab commit: {e}"))?;
    Ok(())
}

// =============================================================================
// 3. LISTENING
// =============================================================================

pub async fn load_listening(pool: &PgPool, user_id: Uuid) -> Result<Vec<ListeningLesson>, String> {
    let lesson_rows = sqlx::query(
        r#"
        SELECT id, youtube_id, youtube_url, title, channel, cefr_level, topic, is_custom, created_at
        FROM public.listening_lessons
        WHERE user_id = $1
        ORDER BY created_at DESC
        "#,
    )
        .persistent(false)
    .bind(user_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("load_listening lessons: {e}"))?;

    if lesson_rows.is_empty() {
        return Ok(Vec::new());
    }

    let seg_rows = sqlx::query(
        r#"
        SELECT s.lesson_id, s.segment_index, s.start_sec, s.end_sec, s.content, s.translation, s.is_completed
        FROM public.listening_segments s
        JOIN public.listening_lessons l ON l.id = s.lesson_id
        WHERE l.user_id = $1
        ORDER BY s.lesson_id, s.segment_index ASC
        "#,
    )
        .persistent(false)
    .bind(user_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("load_listening segments: {e}"))?;

    let mut seg_map: HashMap<Uuid, (Vec<ListeningSegment>, Vec<usize>)> = HashMap::new();
    for r in seg_rows {
        let lid: Uuid = r.get("lesson_id");
        let idx = r.get::<i32, _>("segment_index").max(0) as usize;
        let completed: bool = r.get("is_completed");
        let entry = seg_map.entry(lid).or_default();
        entry.0.push(ListeningSegment {
            index: idx,
            start_sec: r.get("start_sec"),
            end_sec: r.get("end_sec"),
            text: r.get("content"),
            translation: r.get("translation"),
        });
        if completed {
            entry.1.push(idx);
        }
    }

    Ok(lesson_rows
        .into_iter()
        .map(|r| {
            let id: Uuid = r.get("id");
            let (segments, completed_indices) = seg_map.remove(&id).unwrap_or_default();
            ListeningLesson {
                id,
                youtube_id: r.get("youtube_id"),
                youtube_url: r.get("youtube_url"),
                title: r.get("title"),
                channel: r.get("channel"),
                level: r.get("cefr_level"),
                topic: r.get("topic"),
                is_custom: r.get("is_custom"),
                segments,
                completed_indices,
                created_at: r.get("created_at"),
            }
        })
        .collect())
}

pub async fn upsert_listening_lesson(
    pool: &PgPool,
    user_id: Uuid,
    lesson: &ListeningLesson,
) -> Result<(), String> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|e| format!("upsert_listening begin: {e}"))?;

    sqlx::query(
        r#"
        INSERT INTO public.listening_lessons (
            id, user_id, youtube_id, youtube_url, title, channel,
            cefr_level, topic, is_custom, created_at
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
        ON CONFLICT (id) DO UPDATE SET
            title = EXCLUDED.title,
            channel = EXCLUDED.channel,
            cefr_level = EXCLUDED.cefr_level,
            topic = EXCLUDED.topic
        "#,
    )
        .persistent(false)
    .bind(lesson.id)
    .bind(user_id)
    .bind(&lesson.youtube_id)
    .bind(&lesson.youtube_url)
    .bind(&lesson.title)
    .bind(&lesson.channel)
    .bind(&lesson.level)
    .bind(&lesson.topic)
    .bind(lesson.is_custom)
    .bind(lesson.created_at)
    .execute(&mut *tx)
    .await
    .map_err(|e| format!("upsert_listening lesson: {e}"))?;

    sqlx::query("DELETE FROM public.listening_segments WHERE lesson_id = $1")
        .persistent(false)
        .bind(lesson.id)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("upsert_listening clear segs: {e}"))?;

    if !lesson.segments.is_empty() {
        let lids: Vec<Uuid> = vec![lesson.id; lesson.segments.len()];
        let idxs: Vec<i32> = lesson.segments.iter().map(|s| s.index as i32).collect();
        let starts: Vec<f64> = lesson.segments.iter().map(|s| s.start_sec).collect();
        let ends: Vec<f64> = lesson.segments.iter().map(|s| s.end_sec).collect();
        let texts: Vec<&str> = lesson.segments.iter().map(|s| s.text.as_str()).collect();
        let trans: Vec<&str> = lesson
            .segments
            .iter()
            .map(|s| s.translation.as_str())
            .collect();
        let dones: Vec<bool> = lesson
            .segments
            .iter()
            .map(|s| lesson.completed_indices.contains(&s.index))
            .collect();

        sqlx::query(
            r#"
            INSERT INTO public.listening_segments (
                lesson_id, segment_index, start_sec, end_sec, content, translation, is_completed
            )
            SELECT * FROM UNNEST(
                $1::uuid[], $2::int4[], $3::float8[], $4::float8[], $5::text[], $6::text[], $7::bool[]
            )
            "#,
        )
        .persistent(false)
        .bind(&lids)
        .bind(&idxs)
        .bind(&starts)
        .bind(&ends)
        .bind(&texts)
        .bind(&trans)
        .bind(&dones)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("upsert_listening insert segs: {e}"))?;
    }

    tx.commit()
        .await
        .map_err(|e| format!("upsert_listening commit: {e}"))?;
    Ok(())
}

pub async fn get_listening_lesson(
    pool: &PgPool,
    user_id: Uuid,
    lesson_id: Uuid,
) -> Result<Option<ListeningLesson>, String> {
    let row = sqlx::query(
        r#"
        SELECT id, youtube_id, youtube_url, title, channel, cefr_level, topic, is_custom, created_at
        FROM public.listening_lessons
        WHERE id = $1 AND user_id = $2
        "#,
    )
    .persistent(false)
    .bind(lesson_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("get_listening_lesson: {e}"))?;

    let Some(r) = row else {
        return Ok(None);
    };

    let seg_rows = sqlx::query(
        r#"
        SELECT segment_index, start_sec, end_sec, content, translation, is_completed
        FROM public.listening_segments
        WHERE lesson_id = $1
        ORDER BY segment_index ASC
        "#,
    )
    .persistent(false)
    .bind(lesson_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("get_listening_lesson segs: {e}"))?;

    let mut segments = Vec::with_capacity(seg_rows.len());
    let mut completed_indices = Vec::new();
    for sr in seg_rows {
        let idx = sr.get::<i32, _>("segment_index").max(0) as usize;
        if sr.get::<bool, _>("is_completed") {
            completed_indices.push(idx);
        }
        segments.push(ListeningSegment {
            index: idx,
            start_sec: sr.get("start_sec"),
            end_sec: sr.get("end_sec"),
            text: sr.get("content"),
            translation: sr.get("translation"),
        });
    }

    Ok(Some(ListeningLesson {
        id: r.get("id"),
        youtube_id: r.get("youtube_id"),
        youtube_url: r.get("youtube_url"),
        title: r.get("title"),
        channel: r.get("channel"),
        level: r.get("cefr_level"),
        topic: r.get("topic"),
        is_custom: r.get("is_custom"),
        segments,
        completed_indices,
        created_at: r.get("created_at"),
    }))
}

pub async fn mark_listening_segment(
    pool: &PgPool,
    user_id: Uuid,
    lesson_id: Uuid,
    segment_index: usize,
) -> Result<Vec<usize>, String> {
    let updated = sqlx::query(
        r#"
        UPDATE public.listening_segments s
        SET is_completed = TRUE
        FROM public.listening_lessons l
        WHERE s.lesson_id = l.id
          AND l.id = $1
          AND l.user_id = $2
          AND s.segment_index = $3
        "#,
    )
    .persistent(false)
    .bind(lesson_id)
    .bind(user_id)
    .bind(segment_index as i32)
    .execute(pool)
    .await
    .map_err(|e| format!("mark_listening_segment: {e}"))?;

    if updated.rows_affected() == 0 {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM public.listening_lessons WHERE id = $1 AND user_id = $2)",
        )
        .persistent(false)
        .bind(lesson_id)
        .bind(user_id)
        .fetch_one(pool)
        .await
        .map_err(|e| format!("mark_listening_segment check: {e}"))?;
        if !exists {
            return Err("NOT_FOUND".to_string());
        }
    }

    let done_rows = sqlx::query(
        r#"
        SELECT segment_index
        FROM public.listening_segments
        WHERE lesson_id = $1 AND is_completed = TRUE
        ORDER BY segment_index ASC
        "#,
    )
    .persistent(false)
    .bind(lesson_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("mark_listening_segment list: {e}"))?;

    Ok(done_rows
        .into_iter()
        .map(|r| r.get::<i32, _>("segment_index").max(0) as usize)
        .collect())
}

pub async fn delete_listening_lesson(
    pool: &PgPool,
    user_id: Uuid,
    lesson_id: Uuid,
) -> Result<(), String> {
    sqlx::query("DELETE FROM public.listening_lessons WHERE id = $1 AND user_id = $2")
        .persistent(false)
        .bind(lesson_id)
        .bind(user_id)
        .execute(pool)
        .await
        .map_err(|e| format!("delete_listening_lesson: {e}"))?;
    Ok(())
}

// =============================================================================
// 4. SPEAKING
// =============================================================================

pub async fn load_speaking(pool: &PgPool, user_id: Uuid) -> Result<Vec<SpeakingSession>, String> {
    let sess_rows = sqlx::query(
        r#"
        SELECT id, topic_name, topic_en, cefr_level, created_at, updated_at
        FROM public.speaking_sessions
        WHERE user_id = $1
        ORDER BY updated_at DESC
        "#,
    )
        .persistent(false)
    .bind(user_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("load_speaking sessions: {e}"))?;

    if sess_rows.is_empty() {
        return Ok(Vec::new());
    }

    let msg_rows = sqlx::query(
        r#"
        SELECT m.session_id, m.role, m.text_en, m.text_vi, m.is_natural,
               m.teacher_comment_vi, m.corrected_sentence,
               m.corrections, m.suggestions, m.created_at
        FROM public.speaking_messages m
        JOIN public.speaking_sessions s ON s.id = m.session_id
        WHERE s.user_id = $1
        ORDER BY m.session_id, m.turn_order ASC
        "#,
    )
        .persistent(false)
    .bind(user_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("load_speaking messages: {e}"))?;

    let mut msg_map: HashMap<Uuid, Vec<SpeakingMessage>> = HashMap::new();
    for r in msg_rows {
        let sid: Uuid = r.get("session_id");
        let corr_val: serde_json::Value = r.get("corrections");
        let sugg_val: serde_json::Value = r.get("suggestions");
        let corrections: Vec<SpeakingCorrection> =
            serde_json::from_value(corr_val).unwrap_or_default();
        let suggestions: Vec<SpeakingSuggestion> =
            serde_json::from_value(sugg_val).unwrap_or_default();

        msg_map.entry(sid).or_default().push(SpeakingMessage {
            role: r.get("role"),
            text_en: r.get("text_en"),
            text_vi: r.get("text_vi"),
            is_natural: r.get("is_natural"),
            teacher_comment_vi: r.get("teacher_comment_vi"),
            corrected_sentence: r.get("corrected_sentence"),
            corrections,
            suggestions,
            created_at: r.get("created_at"),
        });
    }

    Ok(sess_rows
        .into_iter()
        .map(|r| {
            let id: Uuid = r.get("id");
            SpeakingSession {
                id,
                topic_name: r.get("topic_name"),
                topic_en: r.get("topic_en"),
                level: r.get("cefr_level"),
                messages: msg_map.remove(&id).unwrap_or_default(),
                created_at: r.get("created_at"),
                updated_at: r.get("updated_at"),
            }
        })
        .collect())
}

pub async fn get_speaking_session(
    pool: &PgPool,
    user_id: Uuid,
    session_id: Uuid,
) -> Result<Option<SpeakingSession>, String> {
    let row = sqlx::query(
        r#"
        SELECT id, topic_name, topic_en, cefr_level, created_at, updated_at
        FROM public.speaking_sessions
        WHERE id = $1 AND user_id = $2
        "#,
    )
    .persistent(false)
    .bind(session_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("get_speaking_session: {e}"))?;

    let Some(r) = row else {
        return Ok(None);
    };

    let msg_rows = sqlx::query(
        r#"
        SELECT role, text_en, text_vi, is_natural,
               teacher_comment_vi, corrected_sentence,
               corrections, suggestions, created_at
        FROM public.speaking_messages
        WHERE session_id = $1
        ORDER BY turn_order ASC
        "#,
    )
    .persistent(false)
    .bind(session_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("get_speaking_session msgs: {e}"))?;

    let messages = msg_rows
        .into_iter()
        .map(|mr| {
            let corr_val: serde_json::Value = mr.get("corrections");
            let sugg_val: serde_json::Value = mr.get("suggestions");
            SpeakingMessage {
                role: mr.get("role"),
                text_en: mr.get("text_en"),
                text_vi: mr.get("text_vi"),
                is_natural: mr.get("is_natural"),
                teacher_comment_vi: mr.get("teacher_comment_vi"),
                corrected_sentence: mr.get("corrected_sentence"),
                corrections: serde_json::from_value(corr_val).unwrap_or_default(),
                suggestions: serde_json::from_value(sugg_val).unwrap_or_default(),
                created_at: mr.get("created_at"),
            }
        })
        .collect();

    Ok(Some(SpeakingSession {
        id: r.get("id"),
        topic_name: r.get("topic_name"),
        topic_en: r.get("topic_en"),
        level: r.get("cefr_level"),
        messages,
        created_at: r.get("created_at"),
        updated_at: r.get("updated_at"),
    }))
}

pub async fn insert_speaking_session(
    pool: &PgPool,
    user_id: Uuid,
    session: &SpeakingSession,
) -> Result<(), String> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|e| format!("insert_speaking_session begin: {e}"))?;

    sqlx::query(
        r#"
        INSERT INTO public.speaking_sessions (id, user_id, topic_name, topic_en, cefr_level, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7)
        "#,
    )
        .persistent(false)
    .bind(session.id)
    .bind(user_id)
    .bind(&session.topic_name)
    .bind(&session.topic_en)
    .bind(&session.level)
    .bind(session.created_at)
    .bind(session.updated_at)
    .execute(&mut *tx)
    .await
    .map_err(|e| format!("insert_speaking_session: {e}"))?;

    for (idx, msg) in session.messages.iter().enumerate() {
        let corr = serde_json::to_value(&msg.corrections).unwrap_or_default();
        let sugg = serde_json::to_value(&msg.suggestions).unwrap_or_default();
        sqlx::query(
            r#"
            INSERT INTO public.speaking_messages (
                session_id, turn_order, role, text_en, text_vi, is_natural,
                teacher_comment_vi, corrected_sentence, corrections, suggestions, created_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            "#,
        )
        .persistent(false)
        .bind(session.id)
        .bind(idx as i32)
        .bind(&msg.role)
        .bind(&msg.text_en)
        .bind(&msg.text_vi)
        .bind(msg.is_natural)
        .bind(&msg.teacher_comment_vi)
        .bind(&msg.corrected_sentence)
        .bind(corr)
        .bind(sugg)
        .bind(msg.created_at)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("insert_speaking_session msg: {e}"))?;
    }

    tx.commit()
        .await
        .map_err(|e| format!("insert_speaking_session commit: {e}"))?;
    Ok(())
}

pub async fn append_speaking_turn(
    pool: &PgPool,
    session_id: Uuid,
    start_turn_order: usize,
    user_msg: &SpeakingMessage,
    teacher_msg: &SpeakingMessage,
    updated_at: DateTime<Utc>,
) -> Result<(), String> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|e| format!("append_speaking_turn begin: {e}"))?;

    for (offset, msg) in [user_msg, teacher_msg].into_iter().enumerate() {
        let corr = serde_json::to_value(&msg.corrections).unwrap_or_default();
        let sugg = serde_json::to_value(&msg.suggestions).unwrap_or_default();
        sqlx::query(
            r#"
            INSERT INTO public.speaking_messages (
                session_id, turn_order, role, text_en, text_vi, is_natural,
                teacher_comment_vi, corrected_sentence, corrections, suggestions, created_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            ON CONFLICT (session_id, turn_order) DO UPDATE SET
                text_en = EXCLUDED.text_en,
                text_vi = EXCLUDED.text_vi,
                teacher_comment_vi = EXCLUDED.teacher_comment_vi,
                corrected_sentence = EXCLUDED.corrected_sentence,
                corrections = EXCLUDED.corrections,
                suggestions = EXCLUDED.suggestions
            "#,
        )
        .persistent(false)
        .bind(session_id)
        .bind((start_turn_order + offset) as i32)
        .bind(&msg.role)
        .bind(&msg.text_en)
        .bind(&msg.text_vi)
        .bind(msg.is_natural)
        .bind(&msg.teacher_comment_vi)
        .bind(&msg.corrected_sentence)
        .bind(corr)
        .bind(sugg)
        .bind(msg.created_at)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("append_speaking_turn msg: {e}"))?;
    }

    sqlx::query("UPDATE public.speaking_sessions SET updated_at = $2 WHERE id = $1")
        .persistent(false)
        .bind(session_id)
        .bind(updated_at)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("append_speaking_turn touch: {e}"))?;

    tx.commit()
        .await
        .map_err(|e| format!("append_speaking_turn commit: {e}"))?;
    Ok(())
}

pub async fn delete_speaking_session(
    pool: &PgPool,
    user_id: Uuid,
    session_id: Uuid,
) -> Result<(), String> {
    sqlx::query("DELETE FROM public.speaking_sessions WHERE id = $1 AND user_id = $2")
        .persistent(false)
        .bind(session_id)
        .bind(user_id)
        .execute(pool)
        .await
        .map_err(|e| format!("delete_speaking_session: {e}"))?;
    Ok(())
}

// =============================================================================
// 5. WRITING
// =============================================================================

pub async fn load_writing(pool: &PgPool, user_id: Uuid) -> Result<Vec<WritingLesson>, String> {
    let lesson_rows = sqlx::query(
        r#"
        SELECT id, topic, cefr_level, style, is_custom, created_at
        FROM public.writing_lessons
        WHERE user_id = $1
        ORDER BY created_at DESC
        "#,
    )
        .persistent(false)
    .bind(user_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("load_writing lessons: {e}"))?;

    if lesson_rows.is_empty() {
        return Ok(Vec::new());
    }

    let item_rows = sqlx::query(
        r#"
        SELECT i.lesson_id, i.item_index, i.speaker, i.prompt_vi, i.sample_en,
               i.hints, i.user_answer, i.last_evaluation
        FROM public.writing_items i
        JOIN public.writing_lessons l ON l.id = i.lesson_id
        WHERE l.user_id = $1
        ORDER BY i.lesson_id, i.item_index ASC
        "#,
    )
        .persistent(false)
    .bind(user_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("load_writing items: {e}"))?;

    let mut item_map: HashMap<Uuid, Vec<WritingItem>> = HashMap::new();
    for r in item_rows {
        let lid: Uuid = r.get("lesson_id");
        let hints_val: serde_json::Value = r.get("hints");
        let eval_val: Option<serde_json::Value> = r.get("last_evaluation");
        let hints: Vec<String> = serde_json::from_value(hints_val).unwrap_or_default();
        let last_evaluation: Option<WritingEvaluation> =
            eval_val.and_then(|v| serde_json::from_value(v).ok());

        item_map.entry(lid).or_default().push(WritingItem {
            index: r.get::<i32, _>("item_index").max(0) as usize,
            speaker: r.get("speaker"),
            vi: r.get("prompt_vi"),
            sample_en: r.get("sample_en"),
            hints,
            user_answer: r.get("user_answer"),
            last_evaluation,
        });
    }

    Ok(lesson_rows
        .into_iter()
        .map(|r| {
            let id: Uuid = r.get("id");
            WritingLesson {
                id,
                topic: r.get("topic"),
                level: r.get("cefr_level"),
                style: r.get("style"),
                is_custom: r.get("is_custom"),
                items: item_map.remove(&id).unwrap_or_default(),
                created_at: r.get("created_at"),
            }
        })
        .collect())
}

pub async fn get_writing_lesson(
    pool: &PgPool,
    user_id: Uuid,
    lesson_id: Uuid,
) -> Result<Option<WritingLesson>, String> {
    let row = sqlx::query(
        r#"
        SELECT id, topic, cefr_level, style, is_custom, created_at
        FROM public.writing_lessons
        WHERE id = $1 AND user_id = $2
        "#,
    )
    .persistent(false)
    .bind(lesson_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("get_writing_lesson: {e}"))?;

    let Some(r) = row else {
        return Ok(None);
    };

    let item_rows = sqlx::query(
        r#"
        SELECT item_index, speaker, prompt_vi, sample_en, hints, user_answer, last_evaluation
        FROM public.writing_items
        WHERE lesson_id = $1
        ORDER BY item_index ASC
        "#,
    )
    .persistent(false)
    .bind(lesson_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("get_writing_lesson items: {e}"))?;

    let items = item_rows
        .into_iter()
        .map(|ir| {
            let hints_val: serde_json::Value = ir.get("hints");
            let eval_val: Option<serde_json::Value> = ir.get("last_evaluation");
            WritingItem {
                index: ir.get::<i32, _>("item_index").max(0) as usize,
                speaker: ir.get("speaker"),
                vi: ir.get("prompt_vi"),
                sample_en: ir.get("sample_en"),
                hints: serde_json::from_value(hints_val).unwrap_or_default(),
                user_answer: ir.get("user_answer"),
                last_evaluation: eval_val.and_then(|v| serde_json::from_value(v).ok()),
            }
        })
        .collect();

    Ok(Some(WritingLesson {
        id: r.get("id"),
        topic: r.get("topic"),
        level: r.get("cefr_level"),
        style: r.get("style"),
        is_custom: r.get("is_custom"),
        items,
        created_at: r.get("created_at"),
    }))
}

pub async fn upsert_writing_lesson(
    pool: &PgPool,
    user_id: Uuid,
    lesson: &WritingLesson,
) -> Result<(), String> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|e| format!("upsert_writing_lesson begin: {e}"))?;

    sqlx::query(
        r#"
        INSERT INTO public.writing_lessons (id, user_id, topic, cefr_level, style, is_custom, created_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7)
        ON CONFLICT (id) DO UPDATE SET
            topic = EXCLUDED.topic,
            cefr_level = EXCLUDED.cefr_level,
            style = EXCLUDED.style
        "#,
    )
        .persistent(false)
    .bind(lesson.id)
    .bind(user_id)
    .bind(&lesson.topic)
    .bind(&lesson.level)
    .bind(&lesson.style)
    .bind(lesson.is_custom)
    .bind(lesson.created_at)
    .execute(&mut *tx)
    .await
    .map_err(|e| format!("upsert_writing_lesson: {e}"))?;

    sqlx::query("DELETE FROM public.writing_items WHERE lesson_id = $1")
        .persistent(false)
        .bind(lesson.id)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("upsert_writing_lesson clear items: {e}"))?;

    for it in &lesson.items {
        let hints = serde_json::to_value(&it.hints).unwrap_or_default();
        let eval = it
            .last_evaluation
            .as_ref()
            .and_then(|e| serde_json::to_value(e).ok());
        sqlx::query(
            r#"
            INSERT INTO public.writing_items (
                lesson_id, item_index, speaker, prompt_vi, sample_en,
                hints, user_answer, last_evaluation
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            "#,
        )
        .persistent(false)
        .bind(lesson.id)
        .bind(it.index as i32)
        .bind(&it.speaker)
        .bind(&it.vi)
        .bind(&it.sample_en)
        .bind(hints)
        .bind(&it.user_answer)
        .bind(eval)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("upsert_writing_lesson item: {e}"))?;
    }

    tx.commit()
        .await
        .map_err(|e| format!("upsert_writing_lesson commit: {e}"))?;
    Ok(())
}

pub async fn update_writing_item_eval(
    pool: &PgPool,
    lesson_id: Uuid,
    item_index: usize,
    user_answer: &str,
    evaluation: &WritingEvaluation,
) -> Result<(), String> {
    let eval_json = serde_json::to_value(evaluation).map_err(|e| e.to_string())?;
    sqlx::query(
        r#"
        UPDATE public.writing_items
        SET user_answer = $3, last_evaluation = $4
        WHERE lesson_id = $1 AND item_index = $2
        "#,
    )
        .persistent(false)
    .bind(lesson_id)
    .bind(item_index as i32)
    .bind(user_answer)
    .bind(eval_json)
    .execute(pool)
    .await
    .map_err(|e| format!("update_writing_item_eval: {e}"))?;
    Ok(())
}

pub async fn replace_writing_items(
    pool: &PgPool,
    lesson_id: Uuid,
    style: &str,
    items: &[WritingItem],
) -> Result<(), String> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|e| format!("replace_writing_items begin: {e}"))?;

    sqlx::query("UPDATE public.writing_lessons SET style = $2 WHERE id = $1")
        .persistent(false)
        .bind(lesson_id)
        .bind(style)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("replace_writing_items style: {e}"))?;

    sqlx::query("DELETE FROM public.writing_items WHERE lesson_id = $1")
        .persistent(false)
        .bind(lesson_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("replace_writing_items clear: {e}"))?;

    for it in items {
        let hints = serde_json::to_value(&it.hints).unwrap_or_default();
        sqlx::query(
            r#"
            INSERT INTO public.writing_items (
                lesson_id, item_index, speaker, prompt_vi, sample_en, hints, user_answer, last_evaluation
            )
            VALUES ($1, $2, $3, $4, $5, $6, '', NULL)
            "#,
        )
        .persistent(false)
        .bind(lesson_id)
        .bind(it.index as i32)
        .bind(&it.speaker)
        .bind(&it.vi)
        .bind(&it.sample_en)
        .bind(hints)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("replace_writing_items insert: {e}"))?;
    }

    tx.commit()
        .await
        .map_err(|e| format!("replace_writing_items commit: {e}"))?;
    Ok(())
}

pub async fn delete_writing_lesson(
    pool: &PgPool,
    user_id: Uuid,
    lesson_id: Uuid,
) -> Result<(), String> {
    sqlx::query("DELETE FROM public.writing_lessons WHERE id = $1 AND user_id = $2")
        .persistent(false)
        .bind(lesson_id)
        .bind(user_id)
        .execute(pool)
        .await
        .map_err(|e| format!("delete_writing_lesson: {e}"))?;
    Ok(())
}

pub async fn clear_writing_lessons(pool: &PgPool, user_id: Uuid) -> Result<(), String> {
    sqlx::query("DELETE FROM public.writing_lessons WHERE user_id = $1")
        .persistent(false)
        .bind(user_id)
        .execute(pool)
        .await
        .map_err(|e| format!("clear_writing_lessons: {e}"))?;
    Ok(())
}

// =============================================================================
// 6. READING
// =============================================================================

pub async fn load_reading(pool: &PgPool, user_id: Uuid) -> Result<Vec<ReadingPassage>, String> {
    let p_rows = sqlx::query(
        r#"
        SELECT id, title, subtitle, topic, cefr_level, source_name,
               is_submitted, last_score, created_at
        FROM public.reading_passages
        WHERE user_id = $1
        ORDER BY created_at DESC
        "#,
    )
        .persistent(false)
    .bind(user_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("load_reading passages: {e}"))?;

    if p_rows.is_empty() {
        return Ok(Vec::new());
    }

    let para_rows = sqlx::query(
        r#"
        SELECT rp.passage_id, rp.paragraph_index, rp.content_en, rp.translation_vi
        FROM public.reading_paragraphs rp
        JOIN public.reading_passages p ON p.id = rp.passage_id
        WHERE p.user_id = $1
        ORDER BY rp.passage_id, rp.paragraph_index ASC
        "#,
    )
        .persistent(false)
    .bind(user_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("load_reading paragraphs: {e}"))?;

    let mut para_map: HashMap<Uuid, (Vec<String>, Vec<String>)> = HashMap::new();
    for r in para_rows {
        let pid: Uuid = r.get("passage_id");
        let entry = para_map.entry(pid).or_default();
        entry.0.push(r.get("content_en"));
        entry.1.push(r.get("translation_vi"));
    }

    let group_rows = sqlx::query(
        r#"
        SELECT g.id, g.passage_id, g.title, g.instruction
        FROM public.reading_question_groups g
        JOIN public.reading_passages p ON p.id = g.passage_id
        WHERE p.user_id = $1
        ORDER BY g.passage_id, g.group_order ASC
        "#,
    )
        .persistent(false)
    .bind(user_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("load_reading groups: {e}"))?;

    let q_rows = sqlx::query(
        r#"
        SELECT q.group_id, q.passage_id, q.question_number, q.question_kind,
               q.prompt, q.options, q.correct_answer, q.user_answer, q.explanation
        FROM public.reading_questions q
        JOIN public.reading_passages p ON p.id = q.passage_id
        WHERE p.user_id = $1
        ORDER BY q.group_id, q.question_number ASC
        "#,
    )
        .persistent(false)
    .bind(user_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("load_reading questions: {e}"))?;

    let mut q_by_group: HashMap<Uuid, Vec<ReadingQuestion>> = HashMap::new();
    let mut user_answers_by_passage: HashMap<Uuid, HashMap<String, String>> = HashMap::new();

    for r in q_rows {
        let gid: Uuid = r.get("group_id");
        let pid: Uuid = r.get("passage_id");
        let q_num = r.get::<i32, _>("question_number").max(1) as usize;
        let opts_val: serde_json::Value = r.get("options");
        let exp_val: Option<serde_json::Value> = r.get("explanation");
        let user_ans: String = r.get("user_answer");

        if !user_ans.trim().is_empty() {
            user_answers_by_passage
                .entry(pid)
                .or_default()
                .insert(q_num.to_string(), user_ans);
        }

        q_by_group.entry(gid).or_default().push(ReadingQuestion {
            number: q_num,
            kind: r.get("question_kind"),
            prompt: r.get("prompt"),
            options: serde_json::from_value(opts_val).unwrap_or_default(),
            answer: r.get("correct_answer"),
            explanation: exp_val.and_then(|v| serde_json::from_value(v).ok()),
        });
    }

    let mut groups_by_passage: HashMap<Uuid, Vec<ReadingQuestionGroup>> = HashMap::new();
    for r in group_rows {
        let gid: Uuid = r.get("id");
        let pid: Uuid = r.get("passage_id");
        groups_by_passage
            .entry(pid)
            .or_default()
            .push(ReadingQuestionGroup {
                title: r.get("title"),
                instruction: r.get("instruction"),
                questions: q_by_group.remove(&gid).unwrap_or_default(),
            });
    }

    Ok(p_rows
        .into_iter()
        .map(|r| {
            let id: Uuid = r.get("id");
            let (paragraphs, raw_trans) = para_map.remove(&id).unwrap_or_default();
            let has_trans = raw_trans.iter().any(|t| !t.trim().is_empty());
            let paragraph_translations = if has_trans { raw_trans } else { Vec::new() };
            let last_score: Option<i32> = r.get("last_score");

            ReadingPassage {
                id,
                title: r.get("title"),
                subtitle: r.get("subtitle"),
                topic: r.get("topic"),
                level: r.get("cefr_level"),
                source_name: r.get("source_name"),
                paragraphs,
                paragraph_translations,
                groups: groups_by_passage.remove(&id).unwrap_or_default(),
                user_answers: user_answers_by_passage.remove(&id).unwrap_or_default(),
                submitted: r.get("is_submitted"),
                last_score: last_score.map(|v| v.max(0) as usize),
                created_at: r.get("created_at"),
            }
        })
        .collect())
}

pub async fn get_reading_passage(
    pool: &PgPool,
    user_id: Uuid,
    passage_id: Uuid,
) -> Result<Option<ReadingPassage>, String> {
    let row = sqlx::query(
        r#"
        SELECT id, title, subtitle, topic, cefr_level, source_name,
               is_submitted, last_score, created_at
        FROM public.reading_passages
        WHERE id = $1 AND user_id = $2
        "#,
    )
    .persistent(false)
    .bind(passage_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("get_reading_passage: {e}"))?;

    let Some(r) = row else {
        return Ok(None);
    };

    let para_rows = sqlx::query(
        r#"
        SELECT content_en, translation_vi
        FROM public.reading_paragraphs
        WHERE passage_id = $1
        ORDER BY paragraph_index ASC
        "#,
    )
    .persistent(false)
    .bind(passage_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("get_reading_passage paras: {e}"))?;

    let mut paragraphs = Vec::with_capacity(para_rows.len());
    let mut paragraph_translations = Vec::with_capacity(para_rows.len());
    for pr in para_rows {
        paragraphs.push(pr.get::<String, _>("content_en"));
        paragraph_translations.push(pr.get::<String, _>("translation_vi"));
    }
    if paragraph_translations.iter().all(|t| t.trim().is_empty()) {
        paragraph_translations.clear();
    }

    let group_rows = sqlx::query(
        r#"
        SELECT id, title, instruction
        FROM public.reading_question_groups
        WHERE passage_id = $1
        ORDER BY group_order ASC
        "#,
    )
    .persistent(false)
    .bind(passage_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("get_reading_passage groups: {e}"))?;

    let q_rows = sqlx::query(
        r#"
        SELECT group_id, question_number, question_kind,
               prompt, options, correct_answer, user_answer, explanation
        FROM public.reading_questions
        WHERE passage_id = $1
        ORDER BY question_number ASC
        "#,
    )
    .persistent(false)
    .bind(passage_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("get_reading_passage questions: {e}"))?;

    let mut q_by_group: HashMap<Uuid, Vec<ReadingQuestion>> = HashMap::new();
    let mut user_answers: HashMap<String, String> = HashMap::new();
    for qr in q_rows {
        let gid: Uuid = qr.get("group_id");
        let q_num = qr.get::<i32, _>("question_number").max(1) as usize;
        let opts_val: serde_json::Value = qr.get("options");
        let exp_val: Option<serde_json::Value> = qr.get("explanation");
        let u_ans: String = qr.get("user_answer");
        if !u_ans.trim().is_empty() {
            user_answers.insert(q_num.to_string(), u_ans);
        }
        q_by_group.entry(gid).or_default().push(ReadingQuestion {
            number: q_num,
            kind: qr.get("question_kind"),
            prompt: qr.get("prompt"),
            options: serde_json::from_value(opts_val).unwrap_or_default(),
            answer: qr.get("correct_answer"),
            explanation: exp_val.and_then(|v| serde_json::from_value(v).ok()),
        });
    }

    let groups = group_rows
        .into_iter()
        .map(|gr| {
            let gid: Uuid = gr.get("id");
            ReadingQuestionGroup {
                title: gr.get("title"),
                instruction: gr.get("instruction"),
                questions: q_by_group.remove(&gid).unwrap_or_default(),
            }
        })
        .collect();

    Ok(Some(ReadingPassage {
        id: r.get("id"),
        title: r.get("title"),
        subtitle: r.get("subtitle"),
        topic: r.get("topic"),
        level: r.get("cefr_level"),
        source_name: r.get("source_name"),
        paragraphs,
        paragraph_translations,
        groups,
        user_answers,
        submitted: r.get("is_submitted"),
        last_score: r
            .get::<Option<i32>, _>("last_score")
            .map(|s| s.max(0) as usize),
        created_at: r.get("created_at"),
    }))
}

pub async fn insert_reading_passage(
    pool: &PgPool,
    user_id: Uuid,
    passage: &ReadingPassage,
) -> Result<(), String> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|e| format!("insert_reading_passage begin: {e}"))?;

    sqlx::query(
        r#"
        INSERT INTO public.reading_passages (
            id, user_id, title, subtitle, topic, cefr_level, source_name,
            is_submitted, last_score, created_at
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
        "#,
    )
        .persistent(false)
    .bind(passage.id)
    .bind(user_id)
    .bind(&passage.title)
    .bind(&passage.subtitle)
    .bind(&passage.topic)
    .bind(&passage.level)
    .bind(&passage.source_name)
    .bind(passage.submitted)
    .bind(passage.last_score.map(|s| s as i32))
    .bind(passage.created_at)
    .execute(&mut *tx)
    .await
    .map_err(|e| format!("insert_reading_passage: {e}"))?;

    for (idx, para) in passage.paragraphs.iter().enumerate() {
        let trans = passage
            .paragraph_translations
            .get(idx)
            .map(String::as_str)
            .unwrap_or("");
        sqlx::query(
            r#"
            INSERT INTO public.reading_paragraphs (passage_id, paragraph_index, content_en, translation_vi)
            VALUES ($1, $2, $3, $4)
            "#,
        )
        .persistent(false)
        .bind(passage.id)
        .bind(idx as i32)
        .bind(para)
        .bind(trans)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("insert_reading_passage para: {e}"))?;
    }

    for (g_idx, group) in passage.groups.iter().enumerate() {
        let group_id = Uuid::new_v4();
        sqlx::query(
            r#"
            INSERT INTO public.reading_question_groups (id, passage_id, group_order, title, instruction)
            VALUES ($1, $2, $3, $4, $5)
            "#,
        )
        .persistent(false)
        .bind(group_id)
        .bind(passage.id)
        .bind(g_idx as i32)
        .bind(&group.title)
        .bind(&group.instruction)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("insert_reading_passage group: {e}"))?;

        for q in &group.questions {
            let opts = serde_json::to_value(&q.options).unwrap_or_default();
            let exp = q
                .explanation
                .as_ref()
                .and_then(|e| serde_json::to_value(e).ok());
            let user_ans = passage
                .user_answers
                .get(&q.number.to_string())
                .map(String::as_str)
                .unwrap_or("");
            sqlx::query(
                r#"
                INSERT INTO public.reading_questions (
                    group_id, passage_id, question_number, question_kind,
                    prompt, options, correct_answer, user_answer, explanation
                )
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
                "#,
            )
        .persistent(false)
            .bind(group_id)
            .bind(passage.id)
            .bind(q.number as i32)
            .bind(&q.kind)
            .bind(&q.prompt)
            .bind(opts)
            .bind(&q.answer)
            .bind(user_ans)
            .bind(exp)
            .execute(&mut *tx)
            .await
            .map_err(|e| format!("insert_reading_passage question: {e}"))?;
        }
    }

    tx.commit()
        .await
        .map_err(|e| format!("insert_reading_passage commit: {e}"))?;
    Ok(())
}

pub async fn save_reading_submission(
    pool: &PgPool,
    user_id: Uuid,
    passage_id: Uuid,
    user_answers: &HashMap<String, String>,
    score: usize,
) -> Result<(), String> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|e| format!("save_reading_submission begin: {e}"))?;

    sqlx::query(
        r#"
        UPDATE public.reading_passages
        SET is_submitted = TRUE, last_score = $3
        WHERE id = $1 AND user_id = $2
        "#,
    )
        .persistent(false)
    .bind(passage_id)
    .bind(user_id)
    .bind(score as i32)
    .execute(&mut *tx)
    .await
    .map_err(|e| format!("save_reading_submission passage: {e}"))?;

    sqlx::query("UPDATE public.reading_questions SET user_answer = '' WHERE passage_id = $1")
        .persistent(false)
        .bind(passage_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("save_reading_submission reset answers: {e}"))?;

    for (num_str, ans) in user_answers {
        if let Ok(q_num) = num_str.parse::<i32>() {
            sqlx::query(
                r#"
                UPDATE public.reading_questions
                SET user_answer = $3
                WHERE passage_id = $1 AND question_number = $2
                "#,
            )
        .persistent(false)
            .bind(passage_id)
            .bind(q_num)
            .bind(ans)
            .execute(&mut *tx)
            .await
            .map_err(|e| format!("save_reading_submission q{q_num}: {e}"))?;
        }
    }

    tx.commit()
        .await
        .map_err(|e| format!("save_reading_submission commit: {e}"))?;
    Ok(())
}

pub async fn reset_reading_attempt(
    pool: &PgPool,
    user_id: Uuid,
    passage_id: Uuid,
) -> Result<(), String> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|e| format!("reset_reading_attempt begin: {e}"))?;

    sqlx::query(
        r#"
        UPDATE public.reading_passages
        SET is_submitted = FALSE, last_score = NULL
        WHERE id = $1 AND user_id = $2
        "#,
    )
        .persistent(false)
    .bind(passage_id)
    .bind(user_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| format!("reset_reading_attempt passage: {e}"))?;

    sqlx::query("UPDATE public.reading_questions SET user_answer = '' WHERE passage_id = $1")
        .persistent(false)
        .bind(passage_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("reset_reading_attempt questions: {e}"))?;

    tx.commit()
        .await
        .map_err(|e| format!("reset_reading_attempt commit: {e}"))?;
    Ok(())
}

pub async fn save_reading_explanation(
    pool: &PgPool,
    passage_id: Uuid,
    question_number: usize,
    verified_answer: &str,
    explanation: &ReadingExplanation,
) -> Result<(), String> {
    let exp_json = serde_json::to_value(explanation).map_err(|e| e.to_string())?;
    sqlx::query(
        r#"
        UPDATE public.reading_questions
        SET correct_answer = CASE WHEN correct_answer = '' THEN $3 ELSE correct_answer END,
            explanation = $4
        WHERE passage_id = $1 AND question_number = $2
        "#,
    )
        .persistent(false)
    .bind(passage_id)
    .bind(question_number as i32)
    .bind(verified_answer)
    .bind(exp_json)
    .execute(pool)
    .await
    .map_err(|e| format!("save_reading_explanation: {e}"))?;
    Ok(())
}

pub async fn save_reading_translations(
    pool: &PgPool,
    passage_id: Uuid,
    translations: &[String],
) -> Result<(), String> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|e| format!("save_reading_translations begin: {e}"))?;

    for (idx, trans) in translations.iter().enumerate() {
        sqlx::query(
            r#"
            UPDATE public.reading_paragraphs
            SET translation_vi = $3
            WHERE passage_id = $1 AND paragraph_index = $2
            "#,
        )
        .persistent(false)
        .bind(passage_id)
        .bind(idx as i32)
        .bind(trans)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("save_reading_translations p{idx}: {e}"))?;
    }

    tx.commit()
        .await
        .map_err(|e| format!("save_reading_translations commit: {e}"))?;
    Ok(())
}

pub async fn delete_reading_passage(
    pool: &PgPool,
    user_id: Uuid,
    passage_id: Uuid,
) -> Result<(), String> {
    sqlx::query("DELETE FROM public.reading_passages WHERE id = $1 AND user_id = $2")
        .persistent(false)
        .bind(passage_id)
        .bind(user_id)
        .execute(pool)
        .await
        .map_err(|e| format!("delete_reading_passage: {e}"))?;
    Ok(())
}
