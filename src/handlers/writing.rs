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
use crate::templates::{HtmlTemplate, WritingHubTemplate, WritingRoomTemplate};
use crate::utils::{effective_gemini_key, effective_gemini_model};
use crate::writing::ai::{evaluate_writing_translation, generate_writing_sentences};
use crate::writing::WritingLesson;

#[derive(Debug, Deserialize)]
pub struct CreateWritingForm {
    pub topic: String,
    #[serde(default)]
    pub level: String,
    #[serde(default)]
    pub style: String,
    #[serde(default)]
    pub count: usize,
}

#[derive(Debug, Default, Deserialize)]
pub struct RefreshWritingRequest {
    #[serde(default)]
    pub style: String,
}

#[derive(Debug, Deserialize)]
pub struct CheckWritingRequest {
    pub item_index: usize,
    pub user_answer: String,
}

#[derive(Debug, Serialize)]
struct WritingErrorJson {
    error: String,
}

pub async fn hub(state: CurrentUser) -> Result<impl IntoResponse, AppError> {
    let lessons = queries::load_writing(&state.pool, state.user_id())
        .await
        .map_err(AppError::Internal)?;
    Ok(HtmlTemplate(WritingHubTemplate {
        active_nav: "writing",
        lessons,
        error_message: String::new(),
        prefill_topic: String::new(),
    }))
}

pub async fn create_lesson(
    state: CurrentUser,
    Form(form): Form<CreateWritingForm>,
) -> Response {
    let topic = form.topic.trim().to_string();
    if topic.is_empty() {
        return render_hub_error(&state, "Vui lòng nhập chủ đề bạn muốn luyện viết.", topic).await;
    }

    let Some(api_key) = effective_gemini_key() else {
        return render_hub_error(
            &state,
            "Chưa cấu hình GEMINI_API_KEY trong file .env để AI tạo bài luyện viết.",
            topic,
        )
        .await;
    };
    let model = effective_gemini_model();

    let level = match form.level.trim().to_ascii_uppercase().as_str() {
        "A1" | "A2" | "B1" | "B2" | "C1" => form.level.trim().to_ascii_uppercase(),
        _ => "A2".to_string(),
    };
    let style = if form.style.trim().eq_ignore_ascii_case("dialogue") {
        "dialogue".to_string()
    } else {
        "paragraph".to_string()
    };
    let count = if form.count == 0 {
        10
    } else {
        form.count.clamp(5, 15)
    };

    match generate_writing_sentences(&api_key, &model, &topic, &level, count, &style, None).await {
        Ok(items) => {
            let lesson = WritingLesson {
                id: Uuid::new_v4(),
                topic: topic.clone(),
                level,
                style,
                is_custom: true,
                items,
                created_at: Utc::now(),
            };
            if let Err(err) =
                queries::upsert_writing_lesson(&state.pool, state.user_id(), &lesson).await
            {
                return render_hub_error(
                    &state,
                    &format!("Không thể lưu bài luyện viết vào cơ sở dữ liệu: {err}"),
                    topic,
                )
                .await;
            }
            Redirect::to(&format!("/writing/{}", lesson.id)).into_response()
        }
        Err(err) => render_hub_error(&state, &err, topic).await,
    }
}

async fn render_hub_error(state: &CurrentUser, msg: &str, prefill_topic: String) -> Response {
    let lessons = queries::load_writing(&state.pool, state.user_id())
        .await
        .unwrap_or_default();
    HtmlTemplate(WritingHubTemplate {
        active_nav: "writing",
        lessons,
        error_message: msg.to_string(),
        prefill_topic,
    })
    .into_response()
}

pub async fn room(
    state: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, AppError> {
    let lesson = queries::get_writing_lesson(&state.pool, state.user_id(), id)
        .await
        .map_err(AppError::Internal)?
        .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy bài luyện viết {id}")))?;

    let items_json = serde_json::to_string(&lesson.items)
        .unwrap_or_else(|_| "[]".to_string())
        .replace("</", "<\\/");

    Ok(HtmlTemplate(WritingRoomTemplate {
        active_nav: "writing",
        lesson,
        items_json,
    }))
}

pub async fn check_answer(
    state: CurrentUser,
    Path(id): Path<Uuid>,
    Json(req): Json<CheckWritingRequest>,
) -> Response {
    let answer = req.user_answer.trim();
    if answer.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(WritingErrorJson {
                error: "Hãy nhập bản dịch tiếng Anh của bạn trước khi kiểm tra.".to_string(),
            }),
        )
            .into_response();
    }

    let lesson = match queries::get_writing_lesson(&state.pool, state.user_id(), id).await {
        Ok(Some(l)) => l,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(WritingErrorJson {
                    error: format!("Không tìm thấy bài luyện viết {id}"),
                }),
            )
                .into_response();
        }
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(WritingErrorJson { error: err }),
            )
                .into_response();
        }
    };

    let Some(item) = lesson.items.get(req.item_index) else {
        return (
            StatusCode::NOT_FOUND,
            Json(WritingErrorJson {
                error: "Không tìm thấy câu hỏi tương ứng.".to_string(),
            }),
        )
            .into_response();
    };

    let Some(api_key) = effective_gemini_key() else {
        return (
            StatusCode::PRECONDITION_REQUIRED,
            Json(WritingErrorJson {
                error: "Chưa cấu hình GEMINI_API_KEY trong file .env.".to_string(),
            }),
        )
            .into_response();
    };
    let model = effective_gemini_model();

    match evaluate_writing_translation(
        &api_key,
        &model,
        &lesson.topic,
        &lesson.level,
        &item.vi,
        &item.sample_en,
        answer,
    )
    .await
    {
        Ok(eval) => {
            if let Err(err) =
                queries::update_writing_item_eval(&state.pool, id, req.item_index, answer, &eval)
                    .await
            {
                tracing::error!("Không lưu được kết quả chấm viết: {err}");
            }
            (StatusCode::OK, Json(eval)).into_response()
        }
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(WritingErrorJson { error: err }),
        )
            .into_response(),
    }
}

pub async fn refresh_lesson(
    state: CurrentUser,
    Path(id): Path<Uuid>,
    Json(req): Json<RefreshWritingRequest>,
) -> Response {
    let lesson = match queries::get_writing_lesson(&state.pool, state.user_id(), id).await {
        Ok(Some(l)) => l,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(WritingErrorJson {
                    error: format!("Không tìm thấy bài luyện viết {id}"),
                }),
            )
                .into_response();
        }
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(WritingErrorJson { error: err }),
            )
                .into_response();
        }
    };

    let Some(api_key) = effective_gemini_key() else {
        return (
            StatusCode::PRECONDITION_REQUIRED,
            Json(WritingErrorJson {
                error: "Chưa cấu hình GEMINI_API_KEY trong file .env.".to_string(),
            }),
        )
            .into_response();
    };
    let model = effective_gemini_model();

    let style = match req.style.trim().to_ascii_lowercase().as_str() {
        "dialogue" => "dialogue".to_string(),
        "paragraph" => "paragraph".to_string(),
        _ if lesson.style == "dialogue" => "dialogue".to_string(),
        _ => "paragraph".to_string(),
    };
    let count = lesson.items.len().clamp(5, 15);
    let prev_opening = lesson.items.first().map(|it| it.vi.as_str());

    match generate_writing_sentences(
        &api_key,
        &model,
        &lesson.topic,
        &lesson.level,
        count,
        &style,
        prev_opening,
    )
    .await
    {
        Ok(new_items) => {
            if let Err(err) = queries::replace_writing_items(&state.pool, id, &style, &new_items).await
            {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(WritingErrorJson { error: err }),
                )
                    .into_response();
            }
            (
                StatusCode::OK,
                Json(serde_json::json!({
                    "style": style,
                    "items": new_items
                })),
            )
                .into_response()
        }
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            Json(WritingErrorJson { error: err }),
        )
            .into_response(),
    }
}

pub async fn delete_lesson(
    state: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, AppError> {
    queries::delete_writing_lesson(&state.pool, state.user_id(), id)
        .await
        .map_err(AppError::Internal)?;
    Ok(StatusCode::OK)
}

pub async fn clear_all_lessons(state: CurrentUser) -> Result<impl IntoResponse, AppError> {
    queries::clear_writing_lessons(&state.pool, state.user_id())
        .await
        .map_err(AppError::Internal)?;
    Ok(Redirect::to("/writing"))
}
