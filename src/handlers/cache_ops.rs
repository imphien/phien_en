use axum::extract::{Form, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::IntoResponse;
use serde::Deserialize;

use crate::app::AppState;
use crate::domain::models::CacheSnapshot;
use crate::error::AppError;
use crate::templates::{CachePanelTemplate, HtmlTemplate};

#[derive(Debug, Deserialize)]
pub struct ImportCacheForm {
    pub snapshot_json: String,
}

pub async fn cache_panel(State(state): State<AppState>) -> impl IntoResponse {
    let stats = state.repo.cache_stats();
    HtmlTemplate(CachePanelTemplate {
        active_nav: "cache",
        stats,
        flash_message: String::new(),
        flash_is_error: false,
    })
}

pub async fn export_cache(State(state): State<AppState>) -> Result<impl IntoResponse, AppError> {
    let snapshot = state.repo.export_snapshot();
    let json = serde_json::to_string_pretty(&snapshot)
        .map_err(|e| AppError::Internal(format!("Không thể serialize cache: {e}")))?;

    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        "application/json; charset=utf-8".parse().unwrap(),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        "attachment; filename=\"phien_en_cache_snapshot.json\""
            .parse()
            .unwrap(),
    );

    Ok((StatusCode::OK, headers, json))
}

pub async fn import_cache(
    State(state): State<AppState>,
    Form(form): Form<ImportCacheForm>,
) -> impl IntoResponse {
    let trimmed = form.snapshot_json.trim();
    if trimmed.is_empty() {
        return HtmlTemplate(CachePanelTemplate {
            active_nav: "cache",
            stats: state.repo.cache_stats(),
            flash_message: "Vui lòng dán nội dung JSON hoặc chọn file snapshot trước khi nạp."
                .to_string(),
            flash_is_error: true,
        });
    }

    match serde_json::from_str::<CacheSnapshot>(trimmed) {
        Ok(snapshot) => match state.repo.import_snapshot(snapshot) {
            Ok(stats) => HtmlTemplate(CachePanelTemplate {
                active_nav: "cache",
                stats,
                flash_message: "Đã khôi phục toàn bộ bộ từ và tiến độ SRS vào RAM Cache thành công!"
                    .to_string(),
                flash_is_error: false,
            }),
            Err(err) => HtmlTemplate(CachePanelTemplate {
                active_nav: "cache",
                stats: state.repo.cache_stats(),
                flash_message: err.to_string(),
                flash_is_error: true,
            }),
        },
        Err(err) => HtmlTemplate(CachePanelTemplate {
            active_nav: "cache",
            stats: state.repo.cache_stats(),
            flash_message: format!("JSON không đúng định dạng snapshot: {err}"),
            flash_is_error: true,
        }),
    }
}

pub async fn reset_cache(State(state): State<AppState>) -> impl IntoResponse {
    let stats = state.repo.reset_to_seed();
    HtmlTemplate(CachePanelTemplate {
        active_nav: "cache",
        stats,
        flash_message: "Đã khôi phục RAM Cache về 3 bộ từ vựng mẫu ban đầu.".to_string(),
        flash_is_error: false,
    })
}
