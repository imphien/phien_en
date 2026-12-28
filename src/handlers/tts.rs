use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

use axum::extract::Query;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use tokio::process::Command;

use crate::auth::CurrentUser;

#[derive(Debug, Deserialize)]
pub struct TtsQuery {
    pub text: String,
    #[serde(default)]
    pub lang: String,
}

static TTS_CACHE: OnceLock<RwLock<HashMap<String, Vec<u8>>>> = OnceLock::new();

fn tts_cache() -> &'static RwLock<HashMap<String, Vec<u8>>> {
    TTS_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn sanitize_lang(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "en-gb" | "en_gb" | "uk" => "en-GB",
        "en-au" | "en_au" | "au" => "en-AU",
        "en-ie" | "en_ie" | "ie" => "en-IE",
        _ => "en-US",
    }
}

/// Splits long text into chunks <= 180 chars at sentence/punctuation/word boundaries.
fn split_tts_chunks(text: &str, max_chars: usize) -> Vec<String> {
    let cleaned = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        return Vec::new();
    }
    if cleaned.chars().count() <= max_chars {
        return vec![cleaned];
    }

    let mut chunks = Vec::new();
    let mut current = String::new();

    for word in cleaned.split(' ') {
        if current.is_empty() {
            current.push_str(word);
        } else if current.chars().count() + 1 + word.chars().count() <= max_chars {
            current.push(' ');
            current.push_str(word);
        } else {
            chunks.push(current);
            current = word.to_string();
        }
        // Prefer breaking naturally at sentence boundaries if chunk is already reasonably sized
        if (word.ends_with('.') || word.ends_with('?') || word.ends_with('!'))
            && current.chars().count() >= 60
        {
            chunks.push(current);
            current = String::new();
        }
    }

    if !current.is_empty() {
        chunks.push(current);
    }

    // Safety cap to prevent huge requests
    chunks.truncate(6);
    chunks
}

async fn fetch_tts_chunk(text: &str, lang: &str) -> Result<Vec<u8>, String> {
    let out = Command::new("curl")
        .args([
            "-sSL",
            "--max-time",
            "10",
            "-G",
            "-A",
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36",
            "--data-urlencode",
            "ie=UTF-8",
            "--data-urlencode",
            "client=tw-ob",
            "--data-urlencode",
            &format!("tl={lang}"),
            "--data-urlencode",
            &format!("q={text}"),
            "https://translate.google.com/translate_tts",
        ])
        .output()
        .await
        .map_err(|e| format!("curl error: {e}"))?;

    if !out.status.success() || out.stdout.len() < 256 {
        return Err("TTS audio unavailable".to_string());
    }
    Ok(out.stdout)
}

pub async fn synthesize(_user: CurrentUser, Query(query): Query<TtsQuery>) -> Response {
    let text = query.text.trim();
    if text.is_empty() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let lang = sanitize_lang(&query.lang);
    let cache_key = format!("{lang}::{text}");

    if let Ok(guard) = tts_cache().read() {
        if let Some(bytes) = guard.get(&cache_key) {
            return audio_response(bytes.clone());
        }
    }

    let chunks = split_tts_chunks(text, 175);
    let mut combined = Vec::new();
    for chunk in chunks {
        match fetch_tts_chunk(&chunk, lang).await {
            Ok(bytes) => combined.extend_from_slice(&bytes),
            Err(_) => return StatusCode::BAD_GATEWAY.into_response(),
        }
    }

    if combined.is_empty() {
        return StatusCode::BAD_GATEWAY.into_response();
    }

    if let Ok(mut guard) = tts_cache().write() {
        if guard.len() > 300 {
            guard.clear();
        }
        guard.insert(cache_key, combined.clone());
    }

    audio_response(combined)
}

fn audio_response(bytes: Vec<u8>) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, "audio/mpeg".parse().unwrap());
    headers.insert(
        header::CACHE_CONTROL,
        "public, max-age=86400".parse().unwrap(),
    );
    (StatusCode::OK, headers, bytes).into_response()
}
