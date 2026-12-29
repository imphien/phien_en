use std::collections::HashMap;

use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::{Form, Json};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::CurrentUser;
use crate::db::{queries, vocab};
use crate::domain::models::{CardFilter, CreateCardInput, CreateDeckInput};
use crate::error::AppError;
use crate::reading::ai::{
    explain_reading_question, generate_questions_for_article, generate_reading_by_topic,
    lookup_word_in_context, translate_passage_vi,
};
use crate::reading::{
    is_answer_correct, normalize_level, parse_clean_paragraphs, ReadingExplanation, ReadingPassage,
};
use crate::templates::{HtmlTemplate, ReadingHubTemplate, ReadingRoomTemplate};
use crate::utils::{effective_gemini_key, effective_gemini_model};

#[derive(Debug, Deserialize, Default)]
pub struct HubFilterQuery {
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub level: String,
}

#[derive(Debug, Deserialize)]
pub struct GenerateByTopicForm {
    #[serde(default)]
    pub topic: String,
    #[serde(default)]
    pub level: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateFromTextForm {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub raw_text: String,
    #[serde(default)]
    pub level: String,
}

#[derive(Debug, Deserialize)]
pub struct SubmitAnswersPayload {
    pub answers: HashMap<String, String>,
}

#[derive(Debug, Serialize)]
pub struct QuestionGradeResult {
    pub number: usize,
    pub user_answer: String,
    pub expected: String,
    pub is_correct: bool,
    pub explanation: Option<ReadingExplanation>,
}

#[derive(Debug, Serialize)]
pub struct SubmitAnswersResponse {
    pub score: usize,
    pub total: usize,
    pub results: Vec<QuestionGradeResult>,
}

#[derive(Debug, Deserialize)]
pub struct ExplainQuestionPayload {
    pub question_number: usize,
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Serialize)]
pub struct ExplainQuestionResponse {
    pub question_number: usize,
    pub answer: String,
    pub explanation: ReadingExplanation,
}

#[derive(Debug, Serialize)]
pub struct TranslatePassageResponse {
    pub translations: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct LookupVocabPayload {
    pub text: String,
    #[serde(default)]
    pub context: String,
    #[serde(default)]
    pub passage_title: String,
}

#[derive(Debug, Deserialize)]
pub struct SaveVocabPayload {
    #[serde(default)]
    pub deck_id: String,
    pub word: String,
    #[serde(default)]
    pub phonetic: String,
    #[serde(default)]
    pub part_of_speech: String,
    pub meaning: String,
    #[serde(default)]
    pub example: String,
    #[serde(default)]
    pub example_translation: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Serialize)]
pub struct SimpleDeckOption {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct SaveVocabResponse {
    pub saved: bool,
    pub already_exists: bool,
    pub deck_id: String,
    pub deck_name: String,
    pub message: String,
    pub custom_decks: Vec<SimpleDeckOption>,
}

async fn list_filtered_passages(
    state: &CurrentUser,
    query: &str,
    level: &str,
) -> Result<Vec<ReadingPassage>, AppError> {
    let mut passages = queries::load_reading(&state.pool, state.user_id())
        .await
        .map_err(AppError::Internal)?;

    let q = query.trim().to_lowercase();
    let lv = level.trim().to_uppercase();
    passages.retain(|p| {
        let match_q = q.is_empty()
            || p.title.to_lowercase().contains(&q)
            || p.topic.to_lowercase().contains(&q)
            || p.source_name.to_lowercase().contains(&q);
        let match_lv = lv.is_empty() || lv == "ALL" || p.level.eq_ignore_ascii_case(&lv);
        match_q && match_lv
    });
    passages.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(passages)
}

async fn render_hub_with_error(
    state: &CurrentUser,
    error_message: String,
    prefill_topic: String,
    prefill_mode: &str,
) -> Response {
    let passages = list_filtered_passages(state, "", "").await.unwrap_or_default();
    HtmlTemplate(ReadingHubTemplate {
        active_nav: "reading",
        passages,
        filter_q: String::new(),
        filter_level: String::new(),
        error_message,
        prefill_topic,
        prefill_mode: prefill_mode.to_string(),
    })
    .into_response()
}

pub async fn hub(
    state: CurrentUser,
    Query(query): Query<HubFilterQuery>,
) -> Result<impl IntoResponse, AppError> {
    let passages = list_filtered_passages(&state, &query.q, &query.level).await?;
    Ok(HtmlTemplate(ReadingHubTemplate {
        active_nav: "reading",
        passages,
        filter_q: query.q,
        filter_level: query.level,
        error_message: String::new(),
        prefill_topic: String::new(),
        prefill_mode: "topic".to_string(),
    }))
}

pub async fn generate_from_topic(
    state: CurrentUser,
    Form(form): Form<GenerateByTopicForm>,
) -> Response {
    let topic = form.topic.trim();
    if topic.is_empty() {
        return render_hub_with_error(
            &state,
            "Vui lòng nhập chủ đề để AI tạo bài đọc.".to_string(),
            String::new(),
            "topic",
        )
        .await;
    }

    let Some(api_key) = effective_gemini_key() else {
        return render_hub_with_error(
            &state,
            "Chưa cấu hình GEMINI_API_KEY trong file .env ở thư mục dự án.".to_string(),
            topic.to_string(),
            "topic",
        )
        .await;
    };

    let level = normalize_level(&form.level);
    let model = effective_gemini_model();

    match generate_reading_by_topic(&api_key, &model, topic, &level).await {
        Ok(gen) => {
            let passage = ReadingPassage {
                id: Uuid::new_v4(),
                title: gen.title,
                subtitle: gen.subtitle,
                topic: topic.to_string(),
                level,
                source_name: "AI tạo theo chủ đề".to_string(),
                paragraphs: gen.paragraphs,
                paragraph_translations: Vec::new(),
                groups: gen.groups,
                user_answers: HashMap::new(),
                submitted: false,
                last_score: None,
                created_at: Utc::now(),
            };
            if let Err(err) =
                queries::insert_reading_passage(&state.pool, state.user_id(), &passage).await
            {
                return render_hub_with_error(
                    &state,
                    format!("Không thể lưu bài đọc vào cơ sở dữ liệu: {err}"),
                    topic.to_string(),
                    "topic",
                )
                .await;
            }
            Redirect::to(&format!("/reading/{}", passage.id)).into_response()
        }
        Err(msg) => render_hub_with_error(&state, msg, topic.to_string(), "topic").await,
    }
}

pub async fn create_from_text(
    state: CurrentUser,
    Form(form): Form<CreateFromTextForm>,
) -> Response {
    let paragraphs = parse_clean_paragraphs(&form.raw_text);
    if paragraphs.is_empty() {
        return render_hub_with_error(
            &state,
            "Đoạn văn quá ngắn hoặc chưa hợp lệ. Hãy nhập ít nhất 1 đoạn văn tiếng Anh.".to_string(),
            String::new(),
            "paste",
        )
        .await;
    }

    let Some(api_key) = effective_gemini_key() else {
        return render_hub_with_error(
            &state,
            "Chưa cấu hình GEMINI_API_KEY trong file .env ở thư mục dự án.".to_string(),
            String::new(),
            "paste",
        )
        .await;
    };

    let level = normalize_level(&form.level);
    let title = if form.title.trim().is_empty() {
        let preview = paragraphs[0]
            .split_whitespace()
            .take(8)
            .collect::<Vec<_>>()
            .join(" ");
        format!("{preview}...")
    } else {
        form.title.trim().to_string()
    };

    let model = effective_gemini_model();
    match generate_questions_for_article(&api_key, &model, &title, &level, &paragraphs).await {
        Ok(groups) => {
            let passage = ReadingPassage {
                id: Uuid::new_v4(),
                title,
                subtitle: String::new(),
                topic: String::new(),
                level,
                source_name: "Đoạn văn tự nhập".to_string(),
                paragraphs,
                paragraph_translations: Vec::new(),
                groups,
                user_answers: HashMap::new(),
                submitted: false,
                last_score: None,
                created_at: Utc::now(),
            };
            if let Err(err) =
                queries::insert_reading_passage(&state.pool, state.user_id(), &passage).await
            {
                return render_hub_with_error(
                    &state,
                    format!("Không thể lưu bài đọc vào cơ sở dữ liệu: {err}"),
                    String::new(),
                    "paste",
                )
                .await;
            }
            Redirect::to(&format!("/reading/{}", passage.id)).into_response()
        }
        Err(msg) => render_hub_with_error(&state, msg, String::new(), "paste").await,
    }
}

pub async fn room(
    state: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let uid = state.user_id();
    let passage = queries::get_reading_passage(&state.pool, uid, id)
        .await
        .map_err(AppError::Internal)?
        .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy bài đọc {id}")))?;

    let passage_json = serde_json::to_string(&passage)
        .unwrap_or_else(|_| "{}".to_string())
        .replace("</", "<\\/");

    let custom_decks: Vec<SimpleDeckOption> = vocab::list_custom_decks(&state.pool, uid)
        .await?
        .into_iter()
        .map(|d| SimpleDeckOption {
            id: d.id.to_string(),
            name: d.name,
        })
        .collect();
    let custom_decks_json = serde_json::to_string(&custom_decks)
        .unwrap_or_else(|_| "[]".to_string())
        .replace("</", "<\\/");

    Ok(HtmlTemplate(ReadingRoomTemplate {
        active_nav: "reading",
        passage,
        passage_json,
        custom_decks_json,
    }))
}

pub async fn submit_answers(
    state: CurrentUser,
    Path(id): Path<Uuid>,
    Json(payload): Json<SubmitAnswersPayload>,
) -> Response {
    let uid = state.user_id();
    let mut passage = match queries::get_reading_passage(&state.pool, uid, id).await {
        Ok(Some(p)) => p,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": format!("Không tìm thấy bài đọc {id}") })),
            )
                .into_response();
        }
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": err })),
            )
                .into_response();
        }
    };

    let missing_numbers: Vec<usize> = passage
        .groups
        .iter()
        .flat_map(|g| &g.questions)
        .filter(|q| q.answer.trim().is_empty())
        .map(|q| q.number)
        .collect();

    if !missing_numbers.is_empty() {
        if let Some(api_key) = effective_gemini_key() {
            let model = effective_gemini_model();
            for q_num in missing_numbers {
                if let Some(q) = passage
                    .groups
                    .iter()
                    .flat_map(|g| &g.questions)
                    .find(|q| q.number == q_num)
                    .cloned()
                {
                    if let Ok(exp) = explain_reading_question(&api_key, &model, &passage, &q).await
                    {
                        let _ = queries::save_reading_explanation(
                            &state.pool,
                            id,
                            q_num,
                            &exp.answer_verified,
                            &exp,
                        )
                        .await;
                    }
                }
            }
            if let Ok(Some(reloaded)) = queries::get_reading_passage(&state.pool, uid, id).await {
                passage = reloaded;
            }
        }
    }

    let mut results = Vec::new();
    let mut score = 0usize;

    for group in &passage.groups {
        for q in &group.questions {
            let user_ans = payload
                .answers
                .get(&q.number.to_string())
                .cloned()
                .unwrap_or_default()
                .trim()
                .to_string();
            let expected = q.answer.trim().to_string();
            let ok = is_answer_correct(&expected, &user_ans);
            if ok {
                score += 1;
            }
            results.push(QuestionGradeResult {
                number: q.number,
                user_answer: user_ans,
                expected,
                is_correct: ok,
                explanation: q.explanation.clone(),
            });
        }
    }

    let total = results.len();
    if let Err(err) =
        queries::save_reading_submission(&state.pool, uid, id, &payload.answers, score).await
    {
        tracing::error!("Không lưu được bài nộp reading: {err}");
    }

    Json(SubmitAnswersResponse {
        score,
        total,
        results,
    })
    .into_response()
}

pub async fn reset_attempt(state: CurrentUser, Path(id): Path<Uuid>) -> Response {
    match queries::reset_reading_attempt(&state.pool, state.user_id(), id).await {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": err })),
        )
            .into_response(),
    }
}

pub async fn explain_question(
    state: CurrentUser,
    Path(id): Path<Uuid>,
    Json(payload): Json<ExplainQuestionPayload>,
) -> Response {
    let passage = match queries::get_reading_passage(&state.pool, state.user_id(), id).await {
        Ok(Some(p)) => p,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": format!("Không tìm thấy bài đọc {id}") })),
            )
                .into_response();
        }
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": err })),
            )
                .into_response();
        }
    };

    let Some(question) = passage
        .groups
        .iter()
        .flat_map(|g| &g.questions)
        .find(|q| q.number == payload.question_number)
        .cloned()
    else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": format!("Không tìm thấy câu số {}", payload.question_number) })),
        )
            .into_response();
    };

    if !payload.force {
        if let Some(cached) = question.explanation.clone() {
            return Json(ExplainQuestionResponse {
                question_number: question.number,
                answer: question.answer,
                explanation: cached,
            })
            .into_response();
        }
    }

    let Some(api_key) = effective_gemini_key() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Chưa cấu hình GEMINI_API_KEY trong file .env ở thư mục dự án." })),
        )
            .into_response();
    };

    let model = effective_gemini_model();
    match explain_reading_question(&api_key, &model, &passage, &question).await {
        Ok(exp) => {
            let final_answer = if question.answer.trim().is_empty() {
                exp.answer_verified.clone()
            } else {
                question.answer.clone()
            };
            let _ = queries::save_reading_explanation(
                &state.pool,
                id,
                question.number,
                &exp.answer_verified,
                &exp,
            )
            .await;
            Json(ExplainQuestionResponse {
                question_number: question.number,
                answer: final_answer,
                explanation: exp,
            })
            .into_response()
        }
        Err(msg) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": msg })),
        )
            .into_response(),
    }
}

pub async fn translate_passage(state: CurrentUser, Path(id): Path<Uuid>) -> Response {
    let passage = match queries::get_reading_passage(&state.pool, state.user_id(), id).await {
        Ok(Some(p)) => p,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": format!("Không tìm thấy bài đọc {id}") })),
            )
                .into_response();
        }
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": err })),
            )
                .into_response();
        }
    };

    if passage.paragraph_translations.len() == passage.paragraphs.len()
        && !passage.paragraph_translations.is_empty()
    {
        return Json(TranslatePassageResponse {
            translations: passage.paragraph_translations,
        })
        .into_response();
    }

    let Some(api_key) = effective_gemini_key() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Chưa cấu hình GEMINI_API_KEY trong file .env ở thư mục dự án." })),
        )
            .into_response();
    };

    let model = effective_gemini_model();
    match translate_passage_vi(&api_key, &model, &passage.paragraphs).await {
        Ok(translations) => {
            let _ = queries::save_reading_translations(&state.pool, id, &translations).await;
            Json(TranslatePassageResponse { translations }).into_response()
        }
        Err(msg) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": msg })),
        )
            .into_response(),
    }
}

pub async fn delete_passage(
    state: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    queries::delete_reading_passage(&state.pool, state.user_id(), id)
        .await
        .map_err(AppError::Internal)?;
    Ok((StatusCode::OK, ""))
}

pub async fn lookup_vocab(
    _state: CurrentUser,
    Json(payload): Json<LookupVocabPayload>,
) -> Response {
    let text = payload
        .text
        .trim()
        .trim_matches(|c: char| !c.is_alphanumeric() && c != '\'' && c != '-' && c != '’')
        .trim();

    if text.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Chưa chọn từ hợp lệ." })),
        )
            .into_response();
    }
    if text.len() > 80 || text.split_whitespace().count() > 8 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Hãy chọn 1 từ hoặc cụm từ ngắn (tối đa 8 từ) để tra nghĩa." })),
        )
            .into_response();
    }

    let Some(api_key) = effective_gemini_key() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Chưa cấu hình GEMINI_API_KEY trong file .env để tra nghĩa từ." })),
        )
            .into_response();
    };

    let model = effective_gemini_model();
    match lookup_word_in_context(
        &api_key,
        &model,
        text,
        &payload.context,
        &payload.passage_title,
    )
    .await
    {
        Ok(result) => Json(result).into_response(),
        Err(msg) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": msg })),
        )
            .into_response(),
    }
}

pub async fn save_vocab_to_my_deck(
    state: CurrentUser,
    Json(payload): Json<SaveVocabPayload>,
) -> Response {
    let uid = state.user_id();
    let word = payload.word.trim();
    let meaning = payload.meaning.trim();
    if word.is_empty() || meaning.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Thiếu từ vựng hoặc nghĩa tiếng Việt." })),
        )
            .into_response();
    }

    let target_deck = if !payload.deck_id.trim().is_empty() {
        match Uuid::parse_str(payload.deck_id.trim()) {
            Ok(id) => match vocab::get_deck(&state.pool, uid, id).await {
                Ok(d) => d,
                Err(_) => {
                    return (
                        StatusCode::NOT_FOUND,
                        Json(serde_json::json!({ "error": "Không tìm thấy bộ từ cá nhân đã chọn." })),
                    )
                        .into_response();
                }
            },
            Err(_) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "ID bộ từ không hợp lệ." })),
                )
                    .into_response();
            }
        }
    } else {
        let existing_custom = vocab::list_custom_decks(&state.pool, uid)
            .await
            .unwrap_or_default();
        if let Some(saved_deck) = existing_custom
            .into_iter()
            .find(|d| d.name == "Từ vựng đã lưu")
        {
            saved_deck
        } else {
            match vocab::create_deck(
                &state.pool,
                uid,
                CreateDeckInput {
                    name: "Từ vựng đã lưu".to_string(),
                    description: "Các từ vựng bạn lưu lại trong quá trình học và đọc bài."
                        .to_string(),
                    accent_color: "emerald".to_string(),
                    category: "Đã lưu".to_string(),
                    level: String::new(),
                },
            )
            .await
            {
                Ok(summary) => summary.deck,
                Err(err) => {
                    return (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(serde_json::json!({ "error": err.to_string() })),
                    )
                        .into_response();
                }
            }
        }
    };

    let already_exists = vocab::list_cards(&state.pool, uid, target_deck.id, &CardFilter::default())
        .await
        .map(|cards| {
            let key = word.to_ascii_lowercase();
            cards
                .iter()
                .any(|c| c.word.trim().to_ascii_lowercase() == key)
        })
        .unwrap_or(false);

    if !already_exists {
        if let Err(err) = vocab::create_card(
            &state.pool,
            uid,
            CreateCardInput {
                deck_id: target_deck.id,
                word: word.to_string(),
                phonetic: payload.phonetic.trim().to_string(),
                part_of_speech: if payload.part_of_speech.trim().is_empty() {
                    "phrase".to_string()
                } else {
                    payload.part_of_speech.trim().to_string()
                },
                meaning: meaning.to_string(),
                example: payload.example.trim().to_string(),
                example_translation: payload.example_translation.trim().to_string(),
                notes: payload.notes.trim().to_string(),
            },
        )
        .await
        {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": err.to_string() })),
            )
                .into_response();
        }
    }

    let custom_decks: Vec<SimpleDeckOption> = vocab::list_custom_decks(&state.pool, uid)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|d| SimpleDeckOption {
            id: d.id.to_string(),
            name: d.name,
        })
        .collect();

    let message = if already_exists {
        format!("Từ \"{word}\" đã có trong bộ \"{}\".", target_deck.name)
    } else {
        format!("Đã thêm \"{word}\" vào bộ \"{}\".", target_deck.name)
    };

    Json(SaveVocabResponse {
        saved: true,
        already_exists,
        deck_id: target_deck.id.to_string(),
        deck_name: target_deck.name,
        message,
        custom_decks,
    })
    .into_response()
}
