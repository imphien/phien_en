pub mod queries;
pub mod seeder;

use std::collections::HashMap;
use std::str::FromStr;
use std::time::Duration;

use chrono::{DateTime, Utc};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::PgPool;
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::domain::models::{Card, Deck, ReviewLog};
use crate::listening::ListeningLesson;
use crate::reading::{ReadingExplanation, ReadingPassage};
use crate::speaking::{SpeakingMessage, SpeakingSession};
use crate::writing::{WritingEvaluation, WritingItem, WritingLesson};

const INIT_MIGRATION_SQL: &str = include_str!("../../migrations/001_init.sql");

/// Connects to Supabase PostgreSQL (`DATABASE_URL`) with Supavisor/PgBouncer-safe
/// `statement_cache_capacity(0)` and idempotently applies `migrations/001_init.sql`.
pub async fn connect_and_migrate(database_url: &str) -> Result<PgPool, String> {
    let opts = PgConnectOptions::from_str(database_url.trim())
        .map_err(|e| format!("DATABASE_URL không hợp lệ: {e}"))?
        .statement_cache_capacity(0);

    let pool = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(20))
        .connect_with(opts)
        .await
        .map_err(|e| format!("Không thể kết nối Supabase PostgreSQL: {e}"))?;

    sqlx::raw_sql(INIT_MIGRATION_SQL)
        .execute(&pool)
        .await
        .map_err(|e| format!("Lỗi chạy migration PostgreSQL: {e}"))?;

    tracing::info!("Đã kết nối Supabase PostgreSQL và kiểm tra schema (14 bảng) thành công.");
    Ok(pool)
}

#[derive(Debug)]
pub enum DbOp {
    // Vocabulary & SRS
    UpsertDeck {
        user_id: Uuid,
        deck: Deck,
    },
    DeleteDeck {
        user_id: Uuid,
        deck_id: Uuid,
    },
    UpsertCard {
        user_id: Uuid,
        card: Card,
    },
    DeleteCard {
        user_id: Uuid,
        card_id: Uuid,
    },
    InsertReviewLog {
        user_id: Uuid,
        log: ReviewLog,
    },
    ReplaceAllVocab {
        user_id: Uuid,
        decks: Vec<Deck>,
        cards: Vec<Card>,
        review_logs: Vec<ReviewLog>,
    },

    // Listening
    UpsertListeningLesson {
        user_id: Uuid,
        lesson: ListeningLesson,
    },
    MarkListeningSegment {
        lesson_id: Uuid,
        segment_index: usize,
    },
    DeleteListeningLesson {
        user_id: Uuid,
        lesson_id: Uuid,
    },

    // Speaking
    InsertSpeakingSession {
        user_id: Uuid,
        session: SpeakingSession,
    },
    AppendSpeakingTurn {
        session_id: Uuid,
        start_turn_order: usize,
        user_msg: SpeakingMessage,
        teacher_msg: SpeakingMessage,
        updated_at: DateTime<Utc>,
    },
    DeleteSpeakingSession {
        user_id: Uuid,
        session_id: Uuid,
    },

    // Writing
    UpsertWritingLesson {
        user_id: Uuid,
        lesson: WritingLesson,
    },
    UpdateWritingItemEval {
        lesson_id: Uuid,
        item_index: usize,
        user_answer: String,
        evaluation: WritingEvaluation,
    },
    ReplaceWritingItems {
        lesson_id: Uuid,
        style: String,
        items: Vec<WritingItem>,
    },
    DeleteWritingLesson {
        user_id: Uuid,
        lesson_id: Uuid,
    },

    // Reading
    InsertReadingPassage {
        user_id: Uuid,
        passage: ReadingPassage,
    },
    SaveReadingSubmission {
        user_id: Uuid,
        passage_id: Uuid,
        user_answers: HashMap<String, String>,
        score: usize,
    },
    ResetReadingAttempt {
        user_id: Uuid,
        passage_id: Uuid,
    },
    SaveReadingExplanation {
        passage_id: Uuid,
        question_number: usize,
        verified_answer: String,
        explanation: ReadingExplanation,
    },
    SaveReadingTranslations {
        passage_id: Uuid,
        translations: Vec<String>,
    },
    DeleteReadingPassage {
        user_id: Uuid,
        passage_id: Uuid,
    },
}

/// Ordered write-through handle for a user's normalized PostgreSQL persistence.
/// Guarantees causal ordering of SQL mutations without blocking UI handlers.
#[derive(Debug, Clone)]
pub struct DbWriter {
    tx: mpsc::UnboundedSender<DbOp>,
    user_id: Uuid,
}

impl DbWriter {
    pub fn spawn(pool: PgPool, user_id: Uuid) -> Self {
        let (tx, mut rx) = mpsc::unbounded_channel::<DbOp>();
        tokio::spawn(async move {
            while let Some(op) = rx.recv().await {
                if let Err(err) = execute_op(&pool, op).await {
                    tracing::error!("Lỗi đồng bộ dữ liệu lên Supabase PostgreSQL: {err}");
                }
            }
        });
        Self { tx, user_id }
    }

    pub fn user_id(&self) -> Uuid {
        self.user_id
    }

    pub fn send(&self, op: DbOp) {
        if let Err(err) = self.tx.send(op) {
            tracing::error!("Không thể xếp hàng ghi PostgreSQL: {err}");
        }
    }
}

async fn execute_op(pool: &PgPool, op: DbOp) -> Result<(), String> {
    match op {
        DbOp::UpsertDeck { user_id, deck } => queries::upsert_deck(pool, user_id, &deck).await,
        DbOp::DeleteDeck { user_id, deck_id } => queries::delete_deck(pool, user_id, deck_id).await,
        DbOp::UpsertCard { user_id, card } => queries::upsert_card(pool, user_id, &card).await,
        DbOp::DeleteCard { user_id, card_id } => queries::delete_card(pool, user_id, card_id).await,
        DbOp::InsertReviewLog { user_id, log } => {
            queries::insert_review_log(pool, user_id, &log).await
        }
        DbOp::ReplaceAllVocab {
            user_id,
            decks,
            cards,
            review_logs,
        } => queries::replace_all_vocab(pool, user_id, &decks, &cards, &review_logs).await,

        DbOp::UpsertListeningLesson { user_id, lesson } => {
            queries::upsert_listening_lesson(pool, user_id, &lesson).await
        }
        DbOp::MarkListeningSegment {
            lesson_id,
            segment_index,
        } => queries::mark_listening_segment(pool, lesson_id, segment_index).await,
        DbOp::DeleteListeningLesson { user_id, lesson_id } => {
            queries::delete_listening_lesson(pool, user_id, lesson_id).await
        }

        DbOp::InsertSpeakingSession { user_id, session } => {
            queries::insert_speaking_session(pool, user_id, &session).await
        }
        DbOp::AppendSpeakingTurn {
            session_id,
            start_turn_order,
            user_msg,
            teacher_msg,
            updated_at,
        } => {
            queries::append_speaking_turn(
                pool,
                session_id,
                start_turn_order,
                &user_msg,
                &teacher_msg,
                updated_at,
            )
            .await
        }
        DbOp::DeleteSpeakingSession {
            user_id,
            session_id,
        } => queries::delete_speaking_session(pool, user_id, session_id).await,

        DbOp::UpsertWritingLesson { user_id, lesson } => {
            queries::upsert_writing_lesson(pool, user_id, &lesson).await
        }
        DbOp::UpdateWritingItemEval {
            lesson_id,
            item_index,
            user_answer,
            evaluation,
        } => {
            queries::update_writing_item_eval(pool, lesson_id, item_index, &user_answer, &evaluation)
                .await
        }
        DbOp::ReplaceWritingItems {
            lesson_id,
            style,
            items,
        } => queries::replace_writing_items(pool, lesson_id, &style, &items).await,
        DbOp::DeleteWritingLesson { user_id, lesson_id } => {
            queries::delete_writing_lesson(pool, user_id, lesson_id).await
        }

        DbOp::InsertReadingPassage { user_id, passage } => {
            queries::insert_reading_passage(pool, user_id, &passage).await
        }
        DbOp::SaveReadingSubmission {
            user_id,
            passage_id,
            user_answers,
            score,
        } => queries::save_reading_submission(pool, user_id, passage_id, &user_answers, score).await,
        DbOp::ResetReadingAttempt {
            user_id,
            passage_id,
        } => queries::reset_reading_attempt(pool, user_id, passage_id).await,
        DbOp::SaveReadingExplanation {
            passage_id,
            question_number,
            verified_answer,
            explanation,
        } => {
            queries::save_reading_explanation(
                pool,
                passage_id,
                question_number,
                &verified_answer,
                &explanation,
            )
            .await
        }
        DbOp::SaveReadingTranslations {
            passage_id,
            translations,
        } => queries::save_reading_translations(pool, passage_id, &translations).await,
        DbOp::DeleteReadingPassage {
            user_id,
            passage_id,
        } => queries::delete_reading_passage(pool, user_id, passage_id).await,
    }
}
