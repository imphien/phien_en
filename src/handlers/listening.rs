use axum::extract::{Form, Path, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Json;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::CurrentUser;
use crate::db::{queries, vocab};
use crate::error::AppError;
use crate::listening::ai::analyze_shadowing_with_gemini;
use crate::listening::youtube::{
    extract_youtube_id, fetch_video_metadata, fetch_youtube_captions, parse_manual_transcript,
};
use crate::listening::ListeningLesson;
use crate::templates::{HtmlTemplate, ListeningHubTemplate, ListeningLessonTemplate};
use crate::utils::{effective_gemini_key, effective_gemini_model};

#[derive(Debug, Default, Deserialize)]
pub struct ListeningFilterQuery {
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub level: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateLessonForm {
    pub youtube_url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub level: String,
    #[serde(default)]
    pub topic: String,
    #[serde(default)]
    pub manual_transcript: String,
}

#[derive(Debug, Deserialize)]
pub struct LessonModeQuery {
    #[serde(default)]
    pub mode: String,
}

#[derive(Debug, Deserialize)]
pub struct ShadowingAnalyzeRequest {
    pub target_text: String,
    pub audio_base64: String,
    #[serde(default)]
    pub mime_type: String,
}

#[derive(Debug, Serialize)]
struct JsonError {
    error: String,
    needs_api_key: bool,
}

async fn list_filtered_lessons(
    state: &CurrentUser,
    query: &str,
    level: &str,
) -> Result<Vec<ListeningLesson>, AppError> {
    let mut lessons = queries::load_listening(&state.pool, state.user_id())
        .await
        .map_err(AppError::Internal)?;

    let q = query.trim().to_lowercase();
    let lvl = level.trim().to_ascii_uppercase();
    lessons.retain(|l| {
        if !lvl.is_empty() && l.level.to_ascii_uppercase() != lvl {
            return false;
        }
        if q.is_empty() {
            return true;
        }
        l.title.to_lowercase().contains(&q)
            || l.channel.to_lowercase().contains(&q)
            || l.topic.to_lowercase().contains(&q)
            || l.level.to_lowercase().contains(&q)
    });
    lessons.sort_by(|a, b| {
        b.is_custom
            .cmp(&a.is_custom)
            .then_with(|| b.created_at.cmp(&a.created_at))
    });
    Ok(lessons)
}

pub async fn hub(
    state: CurrentUser,
    Query(query): Query<ListeningFilterQuery>,
) -> Result<impl IntoResponse, AppError> {
    let lessons = list_filtered_lessons(&state, &query.q, &query.level).await?;

    Ok(HtmlTemplate(ListeningHubTemplate {
        active_nav: "listening",
        lessons,
        filter_q: query.q,
        filter_level: query.level.to_ascii_uppercase(),
        error_message: String::new(),
        prefill_url: String::new(),
        prefill_title: String::new(),
        show_manual_box: false,
    }))
}

pub async fn create_lesson(
    state: CurrentUser,
    Form(form): Form<CreateLessonForm>,
) -> Response {
    let url_trimmed = form.youtube_url.trim().to_string();
    let Some(video_id) = extract_youtube_id(&url_trimmed) else {
        return render_hub_with_error(
            &state,
            "Link YouTube không hợp lệ. Hãy dán link dạng https://www.youtube.com/watch?v=... hoặc https://youtu.be/...",
            url_trimmed,
            form.title,
            false,
        )
        .await;
    };

    let (fetched_title, channel) = fetch_video_metadata(&video_id).await;
    let final_title = if form.title.trim().is_empty() {
        fetched_title
    } else {
        form.title.trim().to_string()
    };

    let segments = if !form.manual_transcript.trim().is_empty() {
        let parsed = parse_manual_transcript(&form.manual_transcript);
        if parsed.is_empty() {
            return render_hub_with_error(
                &state,
                "Nội dung phụ đề bạn dán chưa đúng hoặc đang trống.",
                url_trimmed,
                final_title,
                true,
            )
            .await;
        }
        parsed
    } else {
        let gemini_key = effective_gemini_key();
        let gemini_model = effective_gemini_model();
        match fetch_youtube_captions(&video_id, gemini_key.as_deref(), &gemini_model).await {
            Ok(segs) if !segs.is_empty() => segs,
            Ok(_) => {
                return render_hub_with_error(
                    &state,
                    "Video YouTube này không có phụ đề tiếng Anh. Bạn có thể dán phụ đề (SRT hoặc từng câu) ở ô bên dưới để tạo bài học ngay.",
                    url_trimmed,
                    final_title,
                    true,
                )
                .await;
            }
            Err(err) => {
                return render_hub_with_error(&state, &err, url_trimmed, final_title, true).await;
            }
        }
    };

    let level = match form.level.trim().to_ascii_uppercase().as_str() {
        "A1" | "A2" | "B1" | "B2" | "C1" => form.level.trim().to_ascii_uppercase(),
        _ => "B1".to_string(),
    };

    let lesson = ListeningLesson {
        id: Uuid::new_v4(),
        youtube_id: video_id.clone(),
        youtube_url: format!("https://www.youtube.com/watch?v={video_id}"),
        title: final_title.clone(),
        channel,
        level,
        topic: if form.topic.trim().is_empty() {
            "YouTube".to_string()
        } else {
            form.topic.trim().to_string()
        },
        is_custom: true,
        segments,
        completed_indices: Vec::new(),
        created_at: Utc::now(),
    };

    if let Err(err) = queries::upsert_listening_lesson(&state.pool, state.user_id(), &lesson).await {
        return render_hub_with_error(
            &state,
            &format!("Không thể lưu bài học vào cơ sở dữ liệu: {err}"),
            url_trimmed,
            final_title,
            false,
        )
        .await;
    }

    Redirect::to(&format!("/listening/{}", lesson.id)).into_response()
}

async fn render_hub_with_error(
    state: &CurrentUser,
    msg: &str,
    prefill_url: String,
    prefill_title: String,
    show_manual_box: bool,
) -> Response {
    let lessons = list_filtered_lessons(state, "", "").await.unwrap_or_default();

    HtmlTemplate(ListeningHubTemplate {
        active_nav: "listening",
        lessons,
        filter_q: String::new(),
        filter_level: String::new(),
        error_message: msg.to_string(),
        prefill_url,
        prefill_title,
        show_manual_box,
    })
    .into_response()
}

pub async fn delete_lesson(
    state: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, AppError> {
    queries::delete_listening_lesson(&state.pool, state.user_id(), id)
        .await
        .map_err(AppError::Internal)?;
    Ok(StatusCode::OK)
}

pub async fn lesson_view(
    state: CurrentUser,
    Path(id): Path<Uuid>,
    Query(query): Query<LessonModeQuery>,
) -> Result<impl IntoResponse, AppError> {
    let uid = state.user_id();
    let lesson = queries::get_listening_lesson(&state.pool, uid, id)
        .await
        .map_err(AppError::Internal)?
        .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy bài luyện nghe {id}")))?;

    let initial_mode = if query.mode.eq_ignore_ascii_case("shadowing") {
        "shadowing".to_string()
    } else {
        "dictation".to_string()
    };

    let lesson_title_json = serde_json::to_string(&lesson.title)
        .unwrap_or_else(|_| "\"\"".to_string())
        .replace("</", "<\\/");
    let segments_json = serde_json::to_string(&lesson.segments)
        .unwrap_or_else(|_| "[]".to_string())
        .replace("</", "<\\/");
    let completed_json = serde_json::to_string(&lesson.completed_indices)
        .unwrap_or_else(|_| "[]".to_string());

    let custom_decks: Vec<serde_json::Value> = vocab::list_custom_decks(&state.pool, uid)
        .await?
        .into_iter()
        .map(|d| {
            serde_json::json!({
                "id": d.id.to_string(),
                "name": d.name
            })
        })
        .collect();
    let custom_decks_json = serde_json::to_string(&custom_decks)
        .unwrap_or_else(|_| "[]".to_string())
        .replace("</", "<\\/");

    let ai_configured = effective_gemini_key().is_some();

    Ok(HtmlTemplate(ListeningLessonTemplate {
        active_nav: "listening",
        lesson,
        initial_mode,
        lesson_title_json,
        segments_json,
        completed_json,
        custom_decks_json,
        ai_configured,
    }))
}

pub async fn mark_segment_complete(
    state: CurrentUser,
    Path((lesson_id, seg_index)): Path<(Uuid, usize)>,
) -> Result<Json<serde_json::Value>, AppError> {
    let completed =
        queries::mark_listening_segment(&state.pool, state.user_id(), lesson_id, seg_index)
            .await
            .map_err(|e| {
                if e == "NOT_FOUND" {
                    AppError::NotFound(format!("Không tìm thấy bài luyện nghe {lesson_id}"))
                } else {
                    AppError::Internal(e)
                }
            })?;
    Ok(Json(serde_json::json!({ "completed": completed })))
}

pub async fn analyze_shadowing(
    _state: CurrentUser,
    Json(req): Json<ShadowingAnalyzeRequest>,
) -> Response {
    let target = req.target_text.trim();
    if target.is_empty() || req.audio_base64.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(JsonError {
                error: "Thiếu câu mẫu hoặc dữ liệu âm thanh thu âm.".to_string(),
                needs_api_key: false,
            }),
        )
            .into_response();
    }

    let Some(api_key) = effective_gemini_key() else {
        return (
            StatusCode::PRECONDITION_REQUIRED,
            Json(JsonError {
                error: "Chưa cấu hình GEMINI_API_KEY trong file .env.".to_string(),
                needs_api_key: true,
            }),
        )
            .into_response();
    };

    let model = effective_gemini_model();
    let mime = if req.mime_type.trim().is_empty() {
        "audio/webm"
    } else {
        req.mime_type.trim()
    };

    match analyze_shadowing_with_gemini(&api_key, &model, target, req.audio_base64.trim(), mime)
        .await
    {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(JsonError {
                error: err,
                needs_api_key: false,
            }),
        )
            .into_response(),
    }
}
