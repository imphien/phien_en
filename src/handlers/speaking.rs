use axum::extract::{Form, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Json;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::app::AppState;
use crate::error::AppError;
use crate::speaking::ai::coach_speaking_turn;
use crate::speaking::SpeakingMessage;
use crate::templates::{HtmlTemplate, SpeakingHubTemplate, SpeakingRoomTemplate};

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

pub async fn hub(State(state): State<AppState>) -> impl IntoResponse {
    let topics = state.speaking.preset_topics();
    let sessions = state.speaking.list_sessions();

    HtmlTemplate(SpeakingHubTemplate {
        active_nav: "speaking",
        topics,
        sessions,
    })
}

pub async fn start_session(
    State(state): State<AppState>,
    Form(form): Form<StartSpeakingForm>,
) -> impl IntoResponse {
    let custom = form.custom_topic.trim();
    let session = if !custom.is_empty() {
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
        state.speaking.create_session(
            custom.to_string(),
            custom.to_string(),
            level,
            opening_en,
            opening_vi,
        )
    } else {
        let topics = state.speaking.preset_topics();
        let chosen = topics
            .into_iter()
            .find(|t| t.id == form.topic_id.trim())
            .unwrap_or_else(|| state.speaking.preset_topics().remove(0));
        state.speaking.create_session(
            chosen.name_vi,
            chosen.name_en,
            chosen.level,
            chosen.opening_en,
            chosen.opening_vi,
        )
    };

    Redirect::to(&format!("/speaking/{}", session.id))
}

pub async fn room(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let session = state.speaking.get_session(id)?;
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
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<SpeakingTurnRequest>,
) -> Response {
    let session = match state.speaking.get_session(id) {
        Ok(s) => s,
        Err(err) => {
            return (
                StatusCode::NOT_FOUND,
                Json(TurnErrorJson {
                    error: err.to_string(),
                }),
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

    let Some(api_key) = state.listening.effective_gemini_key() else {
        return (
            StatusCode::PRECONDITION_REQUIRED,
            Json(TurnErrorJson {
                error: "Chưa cấu hình GEMINI_API_KEY trong file .env.".to_string(),
            }),
        )
            .into_response();
    };
    let model = state.listening.effective_gemini_model();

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

    if let Err(err) = state
        .speaking
        .append_turn(id, user_msg.clone(), teacher_msg.clone())
    {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(TurnErrorJson {
                error: err.to_string(),
            }),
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
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, AppError> {
    state.speaking.delete_session(id)?;
    Ok(StatusCode::OK)
}
