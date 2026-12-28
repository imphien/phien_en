use std::collections::HashMap;

use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::{Form, Json};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::CurrentUser;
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

fn render_hub_with_error(
    state: &CurrentUser,
    error_message: String,
    prefill_topic: String,
    prefill_mode: &str,
) -> Response {
    let passages = state.reading.list_passages("", "");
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
) -> impl IntoResponse {
    let passages = state.reading.list_passages(&query.q, &query.level);
    HtmlTemplate(ReadingHubTemplate {
        active_nav: "reading",
        passages,
        filter_q: query.q,
        filter_level: query.level,
        error_message: String::new(),
        prefill_topic: String::new(),
        prefill_mode: "topic".to_string(),
    })
}

/// AI generates an original English reading passage on a topic & level (A2–C2),
/// complete with questions, answers, and step-by-step explanations.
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
        );
    }

    let Some(api_key) = state.listening.effective_gemini_key() else {
        return render_hub_with_error(
            &state,
            "Chưa cấu hình GEMINI_API_KEY trong file .env ở thư mục dự án.".to_string(),
            topic.to_string(),
            "topic",
        );
    };

    let level = normalize_level(&form.level);
    let model = state.listening.effective_gemini_model();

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
            let saved = state.reading.add_passage(passage);
            Redirect::to(&format!("/reading/{}", saved.id)).into_response()
        }
        Err(msg) => render_hub_with_error(&state, msg, topic.to_string(), "topic"),
    }
}

/// User pastes an English passage -> cleans into pure paragraphs -> AI generates
/// questions, answers, and step-by-step explanations.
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
        );
    }

    let Some(api_key) = state.listening.effective_gemini_key() else {
        return render_hub_with_error(
            &state,
            "Chưa cấu hình GEMINI_API_KEY trong file .env ở thư mục dự án.".to_string(),
            String::new(),
            "paste",
        );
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

    let model = state.listening.effective_gemini_model();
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
            let saved = state.reading.add_passage(passage);
            Redirect::to(&format!("/reading/{}", saved.id)).into_response()
        }
        Err(msg) => render_hub_with_error(&state, msg, String::new(), "paste"),
    }
}

pub async fn room(
    state: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let passage = state.reading.get_passage(id)?;
    let passage_json = serde_json::to_string(&passage)
        .unwrap_or_else(|_| "{}".to_string())
        .replace("</", "<\\/");

    let custom_decks: Vec<SimpleDeckOption> = state
        .repo
        .list_custom_decks()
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
    let mut passage = match state.reading.get_passage(id) {
        Ok(p) => p,
        Err(err) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": err.to_string() })),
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
        if let Some(api_key) = state.listening.effective_gemini_key() {
            let model = state.listening.effective_gemini_model();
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
                        let _ = state.reading.save_explanation(id, q_num, exp);
                    }
                }
            }
            if let Ok(reloaded) = state.reading.get_passage(id) {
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
    let _ = state.reading.save_submission(id, payload.answers, score);

    Json(SubmitAnswersResponse {
        score,
        total,
        results,
    })
    .into_response()
}

pub async fn reset_attempt(state: CurrentUser, Path(id): Path<Uuid>) -> Response {
    match state.reading.reset_attempt(id) {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(err) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

pub async fn explain_question(
    state: CurrentUser,
    Path(id): Path<Uuid>,
    Json(payload): Json<ExplainQuestionPayload>,
) -> Response {
    let passage = match state.reading.get_passage(id) {
        Ok(p) => p,
        Err(err) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": err.to_string() })),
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

    let Some(api_key) = state.listening.effective_gemini_key() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Chưa cấu hình GEMINI_API_KEY trong file .env ở thư mục dự án." })),
        )
            .into_response();
    };

    let model = state.listening.effective_gemini_model();
    match explain_reading_question(&api_key, &model, &passage, &question).await {
        Ok(exp) => {
            let final_answer = state
                .reading
                .save_explanation(id, question.number, exp.clone())
                .unwrap_or_else(|_| exp.answer_verified.clone());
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
    let passage = match state.reading.get_passage(id) {
        Ok(p) => p,
        Err(err) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": err.to_string() })),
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

    let Some(api_key) = state.listening.effective_gemini_key() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Chưa cấu hình GEMINI_API_KEY trong file .env ở thư mục dự án." })),
        )
            .into_response();
    };

    let model = state.listening.effective_gemini_model();
    match translate_passage_vi(&api_key, &model, &passage.paragraphs).await {
        Ok(translations) => {
            let _ = state.reading.save_translations(id, translations.clone());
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
    state.reading.delete_passage(id)?;
    Ok((StatusCode::OK, ""))
}

/// Looks up the contextual meaning, IPA, part of speech, and example for a word/phrase
/// selected inside a reading passage.
pub async fn lookup_vocab(
    state: CurrentUser,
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

    let Some(api_key) = state.listening.effective_gemini_key() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Chưa cấu hình GEMINI_API_KEY trong file .env để tra nghĩa từ." })),
        )
            .into_response();
    };

    let model = state.listening.effective_gemini_model();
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

/// Saves a looked-up vocabulary word into one of the user's personal decks
/// (auto-creating "Từ vựng đã lưu" if no personal deck is chosen or exists yet).
pub async fn save_vocab_to_my_deck(
    state: CurrentUser,
    Json(payload): Json<SaveVocabPayload>,
) -> Response {
    let word = payload.word.trim();
    let meaning = payload.meaning.trim();
    if word.is_empty() || meaning.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Thiếu từ vựng hoặc nghĩa tiếng Việt." })),
        )
            .into_response();
    }

    // Resolve or create target personal deck
    let target_deck = if !payload.deck_id.trim().is_empty() {
        match Uuid::parse_str(payload.deck_id.trim())
            .ok()
            .and_then(|id| state.repo.get_deck(id).ok())
        {
            Some(d) => d,
            None => {
                return (
                    StatusCode::NOT_FOUND,
                    Json(serde_json::json!({ "error": "Không tìm thấy bộ từ cá nhân đã chọn." })),
                )
                    .into_response();
            }
        }
    } else {
        let existing_custom = state.repo.list_custom_decks();
        if let Some(saved_deck) = existing_custom
            .iter()
            .find(|d| d.name == "Từ vựng đã lưu")
            .cloned()
        {
            saved_deck
        } else {
            match state.repo.create_deck(CreateDeckInput {
                name: "Từ vựng đã lưu".to_string(),
                description: "Các từ vựng bạn lưu lại trong quá trình học và đọc bài.".to_string(),
                accent_color: "emerald".to_string(),
                category: "Đã lưu".to_string(),
                level: String::new(),
            }) {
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

    // Check duplicate (case-insensitive) inside target deck
    let already_exists = state
        .repo
        .list_cards(target_deck.id, &CardFilter::default())
        .map(|cards| {
            let key = word.to_ascii_lowercase();
            cards
                .iter()
                .any(|c| c.word.trim().to_ascii_lowercase() == key)
        })
        .unwrap_or(false);

    if !already_exists {
        if let Err(err) = state.repo.create_card(CreateCardInput {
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
        }) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": err.to_string() })),
            )
                .into_response();
        }
    }

    let custom_decks: Vec<SimpleDeckOption> = state
        .repo
        .list_custom_decks()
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
