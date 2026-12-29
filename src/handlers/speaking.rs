use axum::extract::{Form, Path};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Json;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::CurrentUser;
use crate::db::queries;
use crate::error::AppError;
use crate::speaking::ai::coach_speaking_turn;
use crate::speaking::{preset_topics, SpeakingMessage, SpeakingSession};
use crate::templates::{HtmlTemplate, SpeakingHubTemplate, SpeakingRoomTemplate};
use crate::utils::{effective_gemini_key, effective_gemini_model};

#[derive(Debug, Deserialize)]
pub struct StartSpeakingForm {
    #[serde(default)]
    pub topic_id: String,
    #[serde(default)]
    pub custom_topic: String,
    #[serde(default)]
    pub level: String,
}

#[derive(Debug, Deserialize)]
pub struct SpeakingTurnRequest {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub audio_base64: String,
    #[serde(default)]
    pub mime_type: String,
}

#[derive(Debug, Serialize)]
struct TurnErrorJson {
    error: String,
}

#[derive(Debug, Serialize)]
struct TurnSuccessJson {
    user_message: SpeakingMessage,
    teacher_message: SpeakingMessage,
}

pub async fn hub(state: CurrentUser) -> Result<impl IntoResponse, AppError> {
    let topics = preset_topics();
    let sessions = queries::load_speaking(&state.pool, state.user_id())
        .await
        .map_err(AppError::Internal)?;

    Ok(HtmlTemplate(SpeakingHubTemplate {
        active_nav: "speaking",
        topics,
        sessions,
    }))
}

pub async fn start_session(
    state: CurrentUser,
    Form(form): Form<StartSpeakingForm>,
) -> Result<impl IntoResponse, AppError> {
    let custom = form.custom_topic.trim();
    let (topic_name, topic_en, level, opening_en, opening_vi) = if !custom.is_empty() {
        let level = match form.level.trim().to_ascii_uppercase().as_str() {
            "A1" | "A2" | "B1" | "B2" | "C1" => form.level.trim().to_ascii_uppercase(),
            _ => "B1".to_string(),
        };
        let opening_en = format!(
            "Hi! Today let's talk about \"{custom}\". To get started, what would you like to share about this topic?"
        );
        let opening_vi = format!(
            "Chào bạn! Hôm nay chúng ta cùng luyện nói về chủ đề \"{custom}\" nhé. Để bắt đầu, bạn muốn chia sẻ điều gì về chủ đề này?"
        );
        (
            custom.to_string(),
            custom.to_string(),
            level,
            opening_en,
            opening_vi,
        )
    } else {
        let topics = preset_topics();
        let chosen = topics
            .into_iter()
            .find(|t| t.id == form.topic_id.trim())
            .unwrap_or_else(|| preset_topics().remove(0));
        (
            chosen.name_vi,
            chosen.name_en,
            chosen.level,
            chosen.opening_en,
            chosen.opening_vi,
        )
    };

    let now = Utc::now();
    let session = SpeakingSession {
        id: Uuid::new_v4(),
        topic_name,
        topic_en,
        level,
        messages: vec![SpeakingMessage {
            role: "teacher".to_string(),
            text_en: opening_en,
            text_vi: opening_vi,
            is_natural: true,
            teacher_comment_vi: String::new(),
            corrected_sentence: String::new(),
            corrections: Vec::new(),
            suggestions: Vec::new(),
            created_at: now,
        }],
        created_at: now,
        updated_at: now,
    };

    queries::insert_speaking_session(&state.pool, state.user_id(), &session)
        .await
        .map_err(AppError::Internal)?;

    Ok(Redirect::to(&format!("/speaking/{}", session.id)))
}

pub async fn room(
    state: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let session = queries::get_speaking_session(&state.pool, state.user_id(), id)
        .await
        .map_err(AppError::Internal)?
        .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy phiên luyện nói {id}")))?;

    let messages_json = serde_json::to_string(&session.messages)
        .unwrap_or_else(|_| "[]".to_string())
        .replace("</", "<\\/");

    Ok(HtmlTemplate(SpeakingRoomTemplate {
        active_nav: "speaking",
        session,
        messages_json,
    }))
}

pub async fn send_turn(
    state: CurrentUser,
    Path(id): Path<Uuid>,
    Json(req): Json<SpeakingTurnRequest>,
) -> Response {
    let session = match queries::get_speaking_session(&state.pool, state.user_id(), id).await {
        Ok(Some(s)) => s,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(TurnErrorJson {
                    error: format!("Không tìm thấy phiên luyện nói {id}"),
                }),
            )
                .into_response();
        }
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(TurnErrorJson { error: err }),
            )
                .into_response();
        }
    };

    let has_text = !req.text.trim().is_empty();
    let has_audio = !req.audio_base64.trim().is_empty();
    if !has_text && !has_audio {
        return (
            StatusCode::BAD_REQUEST,
            Json(TurnErrorJson {
                error: "Hãy nói vào micro hoặc nhập câu tiếng Anh để gửi giáo viên.".to_string(),
            }),
        )
            .into_response();
    }

    let Some(api_key) = effective_gemini_key() else {
        return (
            StatusCode::PRECONDITION_REQUIRED,
            Json(TurnErrorJson {
                error: "Chưa cấu hình GEMINI_API_KEY trong file .env.".to_string(),
            }),
        )
            .into_response();
    };
    let model = effective_gemini_model();

    let topic_label = if session.topic_en.is_empty() {
        session.topic_name.clone()
    } else {
        format!("{} ({})", session.topic_en, session.topic_name)
    };

    let turn = match coach_speaking_turn(
        &api_key,
        &model,
        &topic_label,
        &session.level,
        &session.messages,
        if has_text { Some(req.text.trim()) } else { None },
        if has_audio {
            Some(req.audio_base64.trim())
        } else {
            None
        },
        if has_audio {
            Some(req.mime_type.trim())
        } else {
            None
        },
    )
    .await
    {
        Ok(res) => res,
        Err(err) => {
            return (StatusCode::BAD_GATEWAY, Json(TurnErrorJson { error: err })).into_response();
        }
    };

    let now = Utc::now();
    let user_text_final = if !turn.user_transcript.trim().is_empty() {
        turn.user_transcript.trim().to_string()
    } else if has_text {
        req.text.trim().to_string()
    } else {
        "(Bản thu âm không nghe rõ)".to_string()
    };

    let user_msg = SpeakingMessage {
        role: "user".to_string(),
        text_en: user_text_final,
        text_vi: String::new(),
        is_natural: turn.is_natural,
        teacher_comment_vi: String::new(),
        corrected_sentence: String::new(),
        corrections: Vec::new(),
        suggestions: Vec::new(),
        created_at: now,
    };

    let teacher_msg = SpeakingMessage {
        role: "teacher".to_string(),
        text_en: turn.reply_en,
        text_vi: turn.reply_vi,
        is_natural: turn.is_natural,
        teacher_comment_vi: turn.teacher_comment_vi,
        corrected_sentence: turn.corrected_sentence,
        corrections: turn.corrections,
        suggestions: turn.suggestions,
        created_at: now,
    };

    let start_turn_order = session.messages.len();
    if let Err(err) = queries::append_speaking_turn(
        &state.pool,
        id,
        start_turn_order,
        &user_msg,
        &teacher_msg,
        now,
    )
    .await
    {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(TurnErrorJson { error: err }),
        )
            .into_response();
    }

    (
        StatusCode::OK,
        Json(TurnSuccessJson {
            user_message: user_msg,
            teacher_message: teacher_msg,
        }),
    )
        .into_response()
}

pub async fn delete_session(
    state: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, AppError> {
    queries::delete_speaking_session(&state.pool, state.user_id(), id)
        .await
        .map_err(AppError::Internal)?;
    Ok(StatusCode::OK)
}
