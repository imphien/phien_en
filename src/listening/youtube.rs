use serde_json::Value;
use tokio::process::Command;

use crate::listening::ListeningSegment;

const WEB_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";
const ANDROID_UA: &str = "com.google.android.youtube/20.10.38 (Linux; U; Android 14) gzip";
const ANDROID_VR_UA: &str = "com.google.android.apps.youtube.vr.oculus/1.60.19 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip";
const IOS_UA: &str = "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)";
const CONSENT_COOKIE: &str = "CONSENT=PENDING+987; SOCS=CAESHAgBEhJnd3NfMjAyNDA1MjktMF9SQzIaAmVuIAEaBgiA_LyuBg";

/// Extracts the 11-character YouTube video ID from common YouTube URL formats or raw IDs.
pub fn extract_youtube_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    if trimmed.len() == 11
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Some(trimmed.to_string());
    }

    for marker in ["v=", "youtu.be/", "/embed/", "/shorts/", "/live/"] {
        if let Some(pos) = trimmed.find(marker) {
            let rest = &trimmed[pos + marker.len()..];
            let id: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            if id.len() == 11 {
                return Some(id);
            }
        }
    }

    None
}

async fn curl_get(url: &str, user_agent: &str) -> Result<String, String> {
    let out = Command::new("curl")
        .args([
            "-sSL",
            "--max-time",
            "15",
            "-A",
            user_agent,
            "-H",
            "Accept-Language: en-US,en;q=0.9",
            "-b",
            CONSENT_COOKIE,
            url,
        ])
        .output()
        .await
        .map_err(|e| format!("Không thể chạy curl: {e}"))?;

    if !out.status.success() {
        return Err(format!("Yêu cầu HTTP thất bại ({})", out.status));
    }
    String::from_utf8(out.stdout).map_err(|e| format!("Dữ liệu UTF-8 không hợp lệ: {e}"))
}

async fn curl_post_json(url: &str, body: &str, user_agent: &str) -> Result<String, String> {
    use tokio::io::AsyncWriteExt;

    let mut child = Command::new("curl")
        .args([
            "-sSL",
            "--max-time",
            "20",
            "-X",
            "POST",
            "-H",
            "Content-Type: application/json",
            "-H",
            "Accept-Language: en-US,en;q=0.9",
            "-b",
            CONSENT_COOKIE,
            "-A",
            user_agent,
            "--data-binary",
            "@-",
            url,
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("Không thể chạy curl: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(body.as_bytes())
            .await
            .map_err(|e| format!("Lỗi ghi dữ liệu POST: {e}"))?;
    }

    let out = child
        .wait_with_output()
        .await
        .map_err(|e| format!("Lỗi chờ curl: {e}"))?;

    if !out.status.success() {
        return Err(format!("Yêu cầu POST thất bại ({})", out.status));
    }
    String::from_utf8(out.stdout).map_err(|e| format!("Dữ liệu UTF-8 không hợp lệ: {e}"))
}

/// Fetches video title & channel name via official YouTube oEmbed API.
pub async fn fetch_video_metadata(video_id: &str) -> (String, String) {
    let url = format!(
        "https://www.youtube.com/oembed?url=https://www.youtube.com/watch?v={video_id}&format=json"
    );
    if let Ok(raw) = curl_get(&url, WEB_UA).await {
        if let Ok(json) = serde_json::from_str::<Value>(&raw) {
            let title = json
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let author = json
                .get("author_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if !title.is_empty() {
                return (title, author);
            }
        }
    }
    (format!("Video YouTube ({video_id})"), String::new())
}

/// Extracts English timestamped captions from YouTube and splits cleanly into individual sentences
/// separated by periods (`.` / `?` / `!`).
///
/// Strategy cascade:
/// 1. Multi-client YouTube Innertube (`ANDROID_VR`, `ANDROID`, `IOS`, `TVHTML5_SIMPLY_EMBEDDED_PLAYER`)
///    with EU `SOCS`/`CONSENT` cookies.
/// 2. Embedded `captionTracks` from watch HTML.
/// 3. Direct `api/timedtext` XML endpoint.
/// 4. Gemini Native YouTube Video Transcription (`file_data.file_uri`) — immune to cloud datacenter
///    IP blocks (Render / Fly / Railway) and works even if the video has no uploaded captions!
pub async fn fetch_youtube_captions(
    video_id: &str,
    gemini_key: Option<&str>,
    gemini_model: &str,
) -> Result<Vec<ListeningSegment>, String> {
    let watch_url = format!("https://www.youtube.com/watch?v={video_id}&hl=en&bpctr=9999999999");
    let html = curl_get(&watch_url, WEB_UA).await.unwrap_or_default();

    // Strategy 1: Multi-client Innertube player with live INNERTUBE_API_KEY
    if let Some(api_key) = extract_innertube_api_key(&html) {
        let innertube_url = format!(
            "https://www.youtube.com/youtubei/v1/player?key={api_key}&prettyPrint=false"
        );

        let clients: &[(&str, &str, &str)] = &[
            ("ANDROID", "20.10.38", ANDROID_UA),
            ("IOS", "20.10.4", IOS_UA),
            ("ANDROID_VR", "1.60.19", ANDROID_VR_UA),
            ("TVHTML5_SIMPLY_EMBEDDED_PLAYER", "2.0", WEB_UA),
        ];

        for &(client_name, client_version, ua) in clients {
            let mut body_val = serde_json::json!({
                "context": {
                    "client": {
                        "clientName": client_name,
                        "clientVersion": client_version,
                        "hl": "en",
                        "gl": "US"
                    }
                },
                "videoId": video_id
            });
            if client_name == "TVHTML5_SIMPLY_EMBEDDED_PLAYER" {
                body_val["context"]["thirdParty"] = serde_json::json!({
                    "embedUrl": "https://www.youtube.com"
                });
            }

            if let Ok(raw) = curl_post_json(&innertube_url, &body_val.to_string(), ua).await {
                if let Ok(json) = serde_json::from_str::<Value>(&raw) {
                    if let Some(base_url) = pick_english_caption_url(&json) {
                        if let Ok(segments) = download_and_parse_caption_track(&base_url, ua).await
                        {
                            if !segments.is_empty() {
                                tracing::info!(
                                    "Lấy phụ đề YouTube {video_id} thành công qua {client_name} ({} câu).",
                                    segments.len()
                                );
                                return Ok(segments);
                            }
                        }
                    }
                }
            }
        }
    }

    // Strategy 2: Watch page embedded captionTracks
    if let Some(base_url) = extract_caption_url_from_html(&html) {
        if let Ok(segments) = download_and_parse_caption_track(&base_url, WEB_UA).await {
            if !segments.is_empty() {
                tracing::info!(
                    "Lấy phụ đề YouTube {video_id} thành công qua watch HTML ({} câu).",
                    segments.len()
                );
                return Ok(segments);
            }
        }
    }

    // Strategy 3: Direct timedtext endpoint for manual EN captions
    for lang in ["en", "en-US", "en-GB"] {
        let direct_url =
            format!("https://www.youtube.com/api/timedtext?v={video_id}&lang={lang}&fmt=srv3");
        if let Ok(segments) = download_and_parse_caption_track(&direct_url, WEB_UA).await {
            if !segments.is_empty() {
                tracing::info!(
                    "Lấy phụ đề YouTube {video_id} thành công qua timedtext ({} câu).",
                    segments.len()
                );
                return Ok(segments);
            }
        }
    }

    // Strategy 4: Gemini Native YouTube Video Transcription (bypasses datacenter IP blocks!)
    let video_duration_sec = extract_video_duration_sec(&html);
    let ai_err_detail: Option<String> = if let Some(api_key) = gemini_key {
        tracing::info!(
            "YouTube trực tiếp bị giới hạn trên server cho {video_id}, chuyển sang AI chép phụ đề tự động..."
        );
        let mut transcribe_res =
            transcribe_youtube_with_gemini(api_key, gemini_model, video_id, video_duration_sec)
                .await;
        // If configured model has no Free Tier quota (limit: 0), automatically retry with gemini-3.5-flash-lite
        if let Err(ref err) = transcribe_res {
            let low = err.to_lowercase();
            if (low.contains("limit: 0") || low.contains("quota") || low.contains("not found"))
                && !gemini_model.eq_ignore_ascii_case("gemini-3.5-flash-lite")
            {
                tracing::warn!(
                    "Model {gemini_model} bị giới hạn quota/không khả dụng, thử lại với gemini-3.5-flash-lite..."
                );
                transcribe_res = transcribe_youtube_with_gemini(
                    api_key,
                    "gemini-3.5-flash-lite",
                    video_id,
                    video_duration_sec,
                )
                .await;
            }
        }
        match transcribe_res {
            Ok(segments) if !segments.is_empty() => {
                tracing::info!(
                    "AI tạo phụ đề YouTube {video_id} thành công ({} câu).",
                    segments.len()
                );
                return Ok(segments);
            }
            Ok(_) => {
                tracing::warn!("AI trả về danh sách câu trống cho video {video_id}.");
                Some("AI không tách được câu tiếng Anh nào từ video này.".to_string())
            }
            Err(err) => {
                tracing::warn!("AI fallback chép phụ đề YouTube {video_id} thất bại: {err}");
                Some(err)
            }
        }
    } else {
        Some("Chưa cấu hình GEMINI_API_KEY trên server.".to_string())
    };

    let detail_suffix = match ai_err_detail {
        Some(detail) if !detail.is_empty() => format!(" (Chi tiết: {detail})"),
        _ => String::new(),
    };

    Err(format!(
        "Không lấy được phụ đề tiếng Anh tự động từ video YouTube này{detail_suffix}. Bạn có thể dán phụ đề SRT/văn bản ở ô bên dưới để tạo bài học ngay."
    ))
}

fn extract_video_duration_sec(html: &str) -> Option<f64> {
    let marker = "\"lengthSeconds\":\"";
    let start = html.find(marker)? + marker.len();
    let rest = &html[start..];
    let end = rest.find('"')?;
    rest[..end].parse::<f64>().ok().filter(|&v| v > 1.0)
}

#[derive(Debug, serde::Deserialize)]
struct GeminiYoutubeTranscript {
    segments: Vec<GeminiYoutubeSeg>,
}

#[derive(Debug, serde::Deserialize)]
struct GeminiYoutubeSeg {
    #[serde(default, alias = "start", alias = "start_time")]
    start_sec: Option<Value>,
    #[serde(default, alias = "end", alias = "end_time")]
    end_sec: Option<Value>,
    text: String,
    #[serde(default)]
    translation: String,
}

fn parse_flexible_sec(val: &Option<Value>) -> Option<f64> {
    match val {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.contains(':') {
                parse_timestamp_sec(trimmed)
            } else {
                trimmed.parse::<f64>().ok()
            }
        }
        _ => None,
    }
}

async fn transcribe_youtube_with_gemini(
    api_key: &str,
    model: &str,
    video_id: &str,
    video_duration_sec: Option<f64>,
) -> Result<Vec<ListeningSegment>, String> {
    use tokio::io::AsyncWriteExt;

    let model_name = if model.trim().is_empty() {
        "gemini-3.5-flash-lite"
    } else {
        model.trim()
    };
    let video_url = format!("https://www.youtube.com/watch?v={video_id}");

    let prompt = r#"Listen carefully to the spoken English in this YouTube video and transcribe it verbatim into individual complete sentences for an English dictation & shadowing exercise.

RULES:
1. Split strictly by natural COMPLETE grammatical sentences (ending in `.`, `?`, or `!`) — 1 complete sentence per segment (ideal 5 to 24 words). NEVER break a sentence in the middle or leave 1-4 trailing words as a separate fragment.
2. Use precise `"MM:SS.s"` timestamp strings (tenths of a second) for `"start"` and `"end"` matching the video clock (for example: `"00:04.2"`, `"00:58.6"`, `"01:03.4"`, `"02:15.8"` — 1 minute 3.4 seconds MUST be `"01:03.4"`!).
3. IMPORTANT TIMING: `"end"` MUST be slightly AFTER the very last word of that sentence finishes being spoken (never round down or cut off the last 1-2 words!). Timestamps MUST move strictly forward in chronological order.
4. `text`: exact verbatim English spoken sentence with proper punctuation and capitalization (omit `[music]` tags and `>>` arrows).
5. `translation`: natural concise Vietnamese translation of that sentence.
6. NEVER repeat the same sentence twice or loop back to earlier timestamps. Each spoken sentence must appear ONLY ONCE.
7. Transcribe up to the first 50 spoken sentences (or the whole video if shorter). Skip music-only intros/outros.

Return ONLY valid JSON:
{
  "segments": [
    {
      "start": "00:01.0",
      "end": "00:04.6",
      "text": "Example spoken English sentence.",
      "translation": "Câu tiếng Việt dịch sát nghĩa."
    }
  ]
}"#;

    let payload = serde_json::json!({
        "contents": [
            {
                "role": "user",
                "parts": [
                    {
                        "file_data": {
                            "file_uri": video_url
                        },
                        "video_metadata": {
                            "fps": 0.1
                        }
                    },
                    {
                        "text": prompt
                    }
                ]
            }
        ],
        "generationConfig": {
            "temperature": 0.2,
            "responseMimeType": "application/json"
        }
    });

    let payload_str = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
    let endpoint = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{model_name}:generateContent"
    );

    let mut child = Command::new("curl")
        .args([
            "-sS",
            "--max-time",
            "120",
            "-X",
            "POST",
            "-H",
            "Content-Type: application/json",
            "-H",
            &format!("x-goog-api-key: {api_key}"),
            "--data-binary",
            "@-",
            &endpoint,
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("Không thể kết nối Gemini: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(payload_str.as_bytes())
            .await
            .map_err(|e| format!("Lỗi gửi dữ liệu tới Gemini: {e}"))?;
    }

    let out = child
        .wait_with_output()
        .await
        .map_err(|e| format!("Lỗi chờ phản hồi Gemini: {e}"))?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("Gemini request thất bại: {stderr}"));
    }

    let raw_resp = String::from_utf8(out.stdout).map_err(|e| e.to_string())?;
    let resp_json: Value =
        serde_json::from_str(&raw_resp).map_err(|e| format!("JSON phản hồi lỗi: {e}"))?;

    if let Some(err_msg) = resp_json.pointer("/error/message").and_then(Value::as_str) {
        return Err(err_msg.to_string());
    }

    let text_part = extract_gemini_text_part(&resp_json)
        .ok_or_else(|| "AI không trả về nội dung.".to_string())?;

    let cleaned = strip_json_fences(text_part);
    let parsed: GeminiYoutubeTranscript =
        serde_json::from_str(cleaned).map_err(|e| format!("Không đọc được transcript JSON: {e}"))?;

    let mut segments = Vec::new();
    let max_dur = video_duration_sec.unwrap_or(7200.0);
    for s in parsed.segments {
        let txt = clean_caption_text(&s.text);
        if txt.is_empty() {
            continue;
        }
        let word_count = txt.split_whitespace().count().max(2) as f64;
        let est_dur = (word_count * 0.45).clamp(1.2, 8.0);
        let prev_end = segments
            .last()
            .map(|p: &ListeningSegment| p.end_sec)
            .unwrap_or(0.0);

        let mut start = parse_flexible_sec(&s.start_sec).unwrap_or(prev_end).max(0.0);
        if start > max_dur {
            continue;
        }
        let mut end = parse_flexible_sec(&s.end_sec).unwrap_or(start + est_dur);
        if end <= start + 0.5 {
            end = start + est_dur;
        }
        if end > max_dur {
            end = max_dur;
        }
        if start >= end - 0.3 {
            start = (end - est_dur).max(0.0);
        }

        segments.push(ListeningSegment {
            index: segments.len(),
            start_sec: (start * 100.0).round() / 100.0,
            end_sec: (end * 100.0).round() / 100.0,
            text: txt,
            translation: s.translation.trim().to_string(),
        });
    }
    let segments = deduplicate_segments(segments);
    let segments = merge_broken_fragments_and_refine_timings(segments, Some(max_dur));
    Ok(segments)
}

fn extract_gemini_text_part(resp_json: &Value) -> Option<&str> {
    let parts = resp_json
        .pointer("/candidates/0/content/parts")
        .and_then(Value::as_array)?;
    parts
        .iter()
        .rev()
        .find(|p| {
            p.get("thought").and_then(Value::as_bool) != Some(true)
                && p.get("text").and_then(Value::as_str).is_some()
        })
        .or_else(|| parts.iter().rev().find(|p| p.get("text").and_then(Value::as_str).is_some()))
        .and_then(|p| p.get("text"))
        .and_then(Value::as_str)
}

fn strip_json_fences(raw: &str) -> &str {
    let t = raw.trim();
    let stripped = if let Some(rest) = t.strip_prefix("```json") {
        rest.trim().trim_end_matches("```").trim()
    } else if let Some(rest) = t.strip_prefix("```") {
        rest.trim().trim_end_matches("```").trim()
    } else {
        t
    };
    if let (Some(start), Some(end)) = (stripped.find('{'), stripped.rfind('}')) {
        if end > start {
            return &stripped[start..=end];
        }
    }
    stripped
}

fn extract_innertube_api_key(html: &str) -> Option<String> {
    let marker = "\"INNERTUBE_API_KEY\":\"";
    let start = html.find(marker)? + marker.len();
    let rest = &html[start..];
    let end = rest.find('"')?;
    let key = &rest[..end];
    if key.len() >= 20 {
        Some(key.to_string())
    } else {
        None
    }
}

fn pick_english_caption_url(player_json: &Value) -> Option<String> {
    let tracks = player_json
        .pointer("/captions/playerCaptionsTracklistRenderer/captionTracks")
        .and_then(Value::as_array)?;

    let manual_en = tracks.iter().find(|t| {
        let lang = t.get("languageCode").and_then(Value::as_str).unwrap_or("");
        let kind = t.get("kind").and_then(Value::as_str).unwrap_or("");
        lang.starts_with("en") && kind != "asr"
    });
    let any_en = tracks.iter().find(|t| {
        t.get("languageCode")
            .and_then(Value::as_str)
            .unwrap_or("")
            .starts_with("en")
    });

    manual_en
        .or(any_en)
        .or_else(|| tracks.first())
        .and_then(|t| t.get("baseUrl"))
        .and_then(Value::as_str)
        .map(ToString::to_string)
}

fn extract_caption_url_from_html(html: &str) -> Option<String> {
    let marker = "\"captionTracks\":";
    let start = html.find(marker)? + marker.len();
    let rest = &html[start..];
    if !rest.starts_with('[') {
        return None;
    }

    let mut depth = 0i32;
    let mut in_str = false;
    let mut escaped = false;
    let mut end_idx = None;
    for (idx, ch) in rest.char_indices() {
        if in_str {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
            }
        } else {
            match ch {
                '"' => in_str = true,
                '[' => depth += 1,
                ']' => {
                    depth -= 1;
                    if depth == 0 {
                        end_idx = Some(idx + 1);
                        break;
                    }
                }
                _ => {}
            }
        }
    }

    let array_str = &rest[..end_idx?];
    let tracks: Value = serde_json::from_str(array_str).ok()?;
    let wrapped = serde_json::json!({
        "captions": {
            "playerCaptionsTracklistRenderer": {
                "captionTracks": tracks
            }
        }
    });
    pick_english_caption_url(&wrapped)
}

async fn download_and_parse_caption_track(
    base_url: &str,
    user_agent: &str,
) -> Result<Vec<ListeningSegment>, String> {
    if let Ok(raw) = curl_get(base_url, user_agent).await {
        if !raw.trim().is_empty() {
            if let Ok(json) = serde_json::from_str::<Value>(&raw) {
                let segs = parse_json3_captions(&json);
                if !segs.is_empty() {
                    return Ok(segs);
                }
            }
            let xml_segs = parse_xml_captions(&raw);
            if !xml_segs.is_empty() {
                return Ok(xml_segs);
            }
        }
    }

    let json3_url = if base_url.contains("fmt=") {
        base_url.to_string()
    } else if base_url.contains('?') {
        format!("{base_url}&fmt=json3")
    } else {
        format!("{base_url}?fmt=json3")
    };

    if let Ok(raw) = curl_get(&json3_url, user_agent).await {
        if let Ok(json) = serde_json::from_str::<Value>(&raw) {
            let segs = parse_json3_captions(&json);
            if !segs.is_empty() {
                return Ok(segs);
            }
        }
        let xml_segs = parse_xml_captions(&raw);
        if !xml_segs.is_empty() {
            return Ok(xml_segs);
        }
    }

    Err("Phụ đề video trống.".to_string())
}

#[derive(Debug, Clone)]
struct TimedWord {
    start_sec: f64,
    end_sec: f64,
    text: String,
}

fn parse_json3_captions(json: &Value) -> Vec<ListeningSegment> {
    let Some(events) = json.get("events").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut words: Vec<TimedWord> = Vec::new();
    for ev in events {
        let Some(start_ms) = ev.get("tStartMs").and_then(Value::as_f64) else {
            continue;
        };
        let dur_ms = ev.get("dDurationMs").and_then(Value::as_f64).unwrap_or(2500.0);
        let Some(segs) = ev.get("segs").and_then(Value::as_array) else {
            continue;
        };

        let mut raw_pieces: Vec<(f64, Vec<String>)> = Vec::new();
        for seg in segs {
            let Some(piece) = seg.get("utf8").and_then(Value::as_str) else {
                continue;
            };
            let cleaned = clean_caption_text(piece);
            if cleaned.is_empty() {
                continue;
            }
            let offset_ms = seg.get("tOffsetMs").and_then(Value::as_f64).unwrap_or(0.0);
            let w_start = ((start_ms + offset_ms) / 1000.0).max(0.0);
            let tokens: Vec<String> = cleaned.split_whitespace().map(ToString::to_string).collect();
            if !tokens.is_empty() {
                raw_pieces.push((w_start, tokens));
            }
        }
        let block_end = ((start_ms + dur_ms.max(800.0)) / 1000.0).max(0.5);
        let block_words = expand_timed_pieces(&raw_pieces, block_end);
        append_deduped_words(&mut words, block_words);
    }

    build_period_split_sentences(words)
}

/// Parses YouTube timedtext format="3" (`<p t="ms" d="ms"><s t="offset_ms">word</s></p>`)
/// with word-level timestamps, as well as legacy `<text start="s" dur="s">`.
fn parse_xml_captions(xml: &str) -> Vec<ListeningSegment> {
    let mut words: Vec<TimedWord> = Vec::new();

    if xml.contains("<p ") {
        let mut cursor = 0;
        while let Some(rel_start) = xml[cursor..].find("<p ") {
            let tag_start = cursor + rel_start;
            let Some(rel_tag_end) = xml[tag_start..].find('>') else {
                break;
            };
            let attr_str = &xml[tag_start + 3..tag_start + rel_tag_end];
            if attr_str.ends_with('/') {
                cursor = tag_start + rel_tag_end + 1;
                continue;
            }
            let body_start = tag_start + rel_tag_end + 1;
            let Some(rel_close) = xml[body_start..].find("</p>") else {
                break;
            };
            let body = &xml[body_start..body_start + rel_close];
            cursor = body_start + rel_close + 4;

            let Some(p_start_ms) =
                extract_xml_attr(attr_str, "t").and_then(|v| v.parse::<f64>().ok())
            else {
                continue;
            };
            let p_dur_ms = extract_xml_attr(attr_str, "d")
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(3000.0);
            let p_end_sec = ((p_start_ms + p_dur_ms.max(800.0)) / 1000.0).max(0.5);

            if body.contains("<s") {
                let mut raw_pieces: Vec<(f64, Vec<String>)> = Vec::new();
                let mut s_cursor = 0;
                while let Some(rel_s) = body[s_cursor..].find("<s") {
                    let s_tag_start = s_cursor + rel_s;
                    let Some(rel_s_end) = body[s_tag_start..].find('>') else {
                        break;
                    };
                    let s_attrs = &body[s_tag_start + 2..s_tag_start + rel_s_end];
                    let s_body_start = s_tag_start + rel_s_end + 1;
                    let Some(rel_s_close) = body[s_body_start..].find("</s>") else {
                        break;
                    };
                    let s_body = &body[s_body_start..s_body_start + rel_s_close];
                    s_cursor = s_body_start + rel_s_close + 4;

                    let offset_ms = extract_xml_attr(s_attrs, "t")
                        .and_then(|v| v.parse::<f64>().ok())
                        .unwrap_or(0.0);
                    let w_start = ((p_start_ms + offset_ms) / 1000.0).max(0.0);
                    let cleaned = clean_caption_text(&decode_html_entities(s_body));
                    let tokens: Vec<String> =
                        cleaned.split_whitespace().map(ToString::to_string).collect();
                    if !tokens.is_empty() {
                        raw_pieces.push((w_start, tokens));
                    }
                }
                let block_words = expand_timed_pieces(&raw_pieces, p_end_sec);
                append_deduped_words(&mut words, block_words);
            } else {
                let cleaned = clean_caption_text(&decode_html_entities(body));
                if !cleaned.is_empty() {
                    let tokens: Vec<&str> = cleaned.split_whitespace().collect();
                    let mut block_words = Vec::new();
                    push_interpolated_tokens(
                        &mut block_words,
                        &tokens,
                        (p_start_ms / 1000.0).max(0.0),
                        p_end_sec,
                    );
                    append_deduped_words(&mut words, block_words);
                }
            }
        }
    }

    if words.is_empty() && xml.contains("<text ") {
        let mut cursor = 0;
        while let Some(rel_start) = xml[cursor..].find("<text ") {
            let tag_start = cursor + rel_start;
            let Some(rel_tag_end) = xml[tag_start..].find('>') else {
                break;
            };
            let attr_str = &xml[tag_start + 6..tag_start + rel_tag_end];
            let body_start = tag_start + rel_tag_end + 1;
            let Some(rel_close) = xml[body_start..].find("</text>") else {
                break;
            };
            let body = &xml[body_start..body_start + rel_close];
            cursor = body_start + rel_close + 7;

            let start = extract_xml_attr(attr_str, "start")
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(0.0);
            let dur = extract_xml_attr(attr_str, "dur")
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(3.0);

            let cleaned = clean_caption_text(&decode_html_entities(body));
            if !cleaned.is_empty() {
                let tokens: Vec<&str> = cleaned.split_whitespace().collect();
                let mut block_words = Vec::new();
                push_interpolated_tokens(&mut block_words, &tokens, start, start + dur.max(1.0));
                append_deduped_words(&mut words, block_words);
            }
        }
    }

    build_period_split_sentences(words)
}

/// Appends a caption cue block while trimming rolling-caption suffix/prefix word overlaps
/// (e.g. YouTube 2-line scrolling captions where line 2 of cue N repeats as line 1 of cue N+1).
fn append_deduped_words(acc: &mut Vec<TimedWord>, block: Vec<TimedWord>) {
    if block.is_empty() {
        return;
    }
    if acc.is_empty() {
        acc.extend(block);
        return;
    }

    let max_k = acc.len().min(block.len()).min(16);
    let mut skip = 0usize;
    for k in (2..=max_k).rev() {
        let time_gap = (block[0].start_sec - acc[acc.len() - k].start_sec).abs();
        if time_gap > 8.0 {
            continue;
        }
        let matches = acc[acc.len() - k..]
            .iter()
            .zip(block[..k].iter())
            .all(|(a, b)| {
                normalize_sentence_for_dedup(&a.text) == normalize_sentence_for_dedup(&b.text)
            });
        if matches {
            skip = k;
            break;
        }
    }

    // Also skip exact 1-word duplicate if timestamp is virtually identical (< 0.25s)
    if skip == 0 && block.len() == 1 {
        if let Some(last) = acc.last() {
            if (block[0].start_sec - last.start_sec).abs() < 0.25
                && normalize_sentence_for_dedup(&last.text)
                    == normalize_sentence_for_dedup(&block[0].text)
            {
                return;
            }
        }
    }

    acc.extend(block.into_iter().skip(skip));
}

/// Expands `(start_sec, tokens)` pieces inside one caption event into individual `TimedWord`s.
/// If a single `<s>` / `utf8` piece holds multiple words, interpolates each word's timestamp
/// across `[piece_start, next_piece_start]` so sentence splits inside a piece never clamp back to `piece_start`.
fn expand_timed_pieces(pieces: &[(f64, Vec<String>)], block_end: f64) -> Vec<TimedWord> {
    let mut out = Vec::new();
    for i in 0..pieces.len() {
        let (start, ref tokens) = pieces[i];
        let next_start = pieces.get(i + 1).map(|(ns, _)| *ns);
        let piece_end = match next_start {
            Some(ns) if ns > start + 0.08 => ns,
            _ => block_end.max(start + (tokens.len() as f64) * 0.35),
        };
        if tokens.len() == 1 {
            out.push(TimedWord {
                start_sec: start,
                end_sec: piece_end.max(start + 0.35),
                text: tokens[0].clone(),
            });
        } else {
            let refs: Vec<&str> = tokens.iter().map(String::as_str).collect();
            push_interpolated_tokens(&mut out, &refs, start, piece_end);
        }
    }
    out
}

fn push_interpolated_tokens(words: &mut Vec<TimedWord>, tokens: &[&str], start: f64, end: f64) {
    if tokens.is_empty() {
        return;
    }
    let span = (end - start).max(0.4);
    let step = span / (tokens.len() as f64);
    for (i, tok) in tokens.iter().enumerate() {
        let w_start = start + step * (i as f64);
        let w_end = start + step * ((i + 1) as f64);
        words.push(TimedWord {
            start_sec: w_start,
            end_sec: w_end,
            text: (*tok).to_string(),
        });
    }
}

fn estimate_word_spoken_sec(word: &str) -> f64 {
    let alpha_len = word.chars().filter(|c| c.is_ascii_alphanumeric()).count();
    ((alpha_len as f64) * 0.068 + 0.18).clamp(0.36, 0.85)
}

/// Groups timed words into complete sentences separated by sentence-ending punctuation (`.`, `?`, `!`),
/// avoiding mid-sentence cuts that leave 1–4 trailing words orphaned and protecting the final word's audio tail.
fn build_period_split_sentences(mut words: Vec<TimedWord>) -> Vec<ListeningSegment> {
    if words.is_empty() {
        return Vec::new();
    }

    // Refine each word's end_sec to not overshoot the next word's start_sec while keeping a natural minimum duration
    for i in 0..words.len().saturating_sub(1) {
        let next_start = words[i + 1].start_sec;
        if next_start > words[i].start_sec + 0.08 {
            words[i].end_sec = next_start;
        }
    }

    let mut sentences: Vec<ListeningSegment> = Vec::new();
    let mut cur_words: Vec<String> = Vec::new();
    let mut cur_start = 0.0f64;
    let mut cur_end = 0.0f64;

    for (idx, w) in words.iter().enumerate() {
        if cur_words.is_empty() {
            cur_start = w.start_sec;
        }
        cur_words.push(w.text.clone());
        let min_finish = w.start_sec + estimate_word_spoken_sec(&w.text);
        cur_end = w.end_sec.max(min_finish).max(cur_start + 0.6);

        let next_word = words.get(idx + 1);
        let next_start = next_word.map(|nw| nw.start_sec);

        // Look ahead to see if a real sentence ending is just 1–6 words away
        let dist_to_ender = (1..=6).find(|&offset| {
            words.get(idx + offset).map_or(false, |fw| {
                let after_fw = words.get(idx + offset + 1).map(|nw| nw.text.as_str());
                is_sentence_ender_with_next(&fw.text, after_fw)
            })
        });

        let real_ender =
            is_sentence_ender_with_next(&w.text, next_word.map(|nw| nw.text.as_str()));

        let remaining_total = words.len().saturating_sub(idx + 1);
        let near_transcript_end = remaining_total > 0 && remaining_total <= 5;

        // Only split on a long silence pause if we already have a meaningful phrase AND
        // we aren't leaving just 1–3 words dangling before the real period (or transcript end)
        let big_pause = next_start.map_or(false, |ns| ns - w.start_sec > 4.2)
            && cur_words.len() >= 4
            && !near_transcript_end
            && dist_to_ender.map_or(true, |d| d > 3);

        // Soft split very long unpunctuated runs at a clause comma, or hard-split at >= 32 words
        // ONLY when a real sentence ending (or transcript end) is NOT within the next 5–6 words
        let is_clause_break = (w.text.ends_with(',') || w.text.ends_with(';') || w.text.ends_with(':'))
            && cur_words.len() >= 18
            && !near_transcript_end
            && dist_to_ender.map_or(true, |d| d >= 5);
        let too_long_no_near_end =
            cur_words.len() >= 32 && !near_transcript_end && dist_to_ender.is_none();
        let extreme_hard_cap = cur_words.len() >= 42;

        let ends_here = real_ender || big_pause || is_clause_break || too_long_no_near_end || extreme_hard_cap;

        if ends_here {
            // Protect the final word's spoken duration: never clamp back onto `w.start_sec`!
            let padded_end = match next_start {
                Some(ns) if ns > w.start_sec + 0.25 => {
                    let target = cur_end.max(min_finish);
                    if ns >= target {
                        target.min(ns).max(cur_start + 0.7)
                    } else {
                        // Next word timestamp is slightly tight; allow natural finish up to ns + 0.18s
                        target.min(ns + 0.18).max(cur_start + 0.7)
                    }
                }
                _ => cur_end.max(min_finish) + 0.45,
            };
            sentences.push(ListeningSegment {
                index: sentences.len(),
                start_sec: (cur_start * 100.0).round() / 100.0,
                end_sec: (padded_end * 100.0).round() / 100.0,
                text: cur_words.join(" "),
                translation: String::new(),
            });
            cur_words.clear();
        }
    }

    if !cur_words.is_empty() {
        sentences.push(ListeningSegment {
            index: sentences.len(),
            start_sec: (cur_start * 100.0).round() / 100.0,
            end_sec: ((cur_end + 0.5) * 100.0).round() / 100.0,
            text: cur_words.join(" "),
            translation: String::new(),
        });
    }

    let deduped = deduplicate_segments(sentences);
    merge_broken_fragments_and_refine_timings(deduped, None)
}

fn normalize_sentence_for_dedup(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Removes duplicate consecutive/nearby sentences and trims rolling-caption overlaps
/// (common in YouTube auto-generated captions and LLM transcriptions).
fn deduplicate_segments(raw: Vec<ListeningSegment>) -> Vec<ListeningSegment> {
    let mut cleaned: Vec<ListeningSegment> = Vec::with_capacity(raw.len());

    for mut seg in raw {
        seg.text = seg.text.split_whitespace().collect::<Vec<_>>().join(" ");
        let norm = normalize_sentence_for_dedup(&seg.text);
        if norm.is_empty() {
            continue;
        }

        // 1. Check against the last 4 segments for exact duplicate or containment within nearby window
        let mut is_dup = false;
        let check_from = cleaned.len().saturating_sub(4);
        for prev in &mut cleaned[check_from..] {
            let prev_norm = normalize_sentence_for_dedup(&prev.text);
            let near_in_time = (seg.start_sec - prev.start_sec).abs() <= 10.0;
            if norm == prev_norm {
                is_dup = true;
                break;
            }
            if near_in_time && prev_norm.contains(&norm) && norm.len() >= 10 {
                is_dup = true;
                break;
            }
            if near_in_time && norm.contains(&prev_norm) && prev_norm.len() >= 10 {
                // Current segment is a fuller version of previous rolling caption: replace previous
                prev.text = seg.text.clone();
                if !seg.translation.is_empty() {
                    prev.translation = seg.translation.clone();
                }
                prev.end_sec = prev.end_sec.max(seg.end_sec);
                is_dup = true;
                break;
            }
        }
        if is_dup {
            continue;
        }

        // 2. Trim rolling-caption prefix overlap (when start of seg repeats >= 3 trailing words of prev)
        if let Some(prev) = cleaned.last() {
            let prev_words: Vec<&str> = prev.text.split_whitespace().collect();
            let cur_words: Vec<&str> = seg.text.split_whitespace().collect();
            let max_overlap = prev_words.len().min(cur_words.len()).min(12);
            let mut overlap_len = 0usize;
            for k in (3..=max_overlap).rev() {
                let tail_match = prev_words[prev_words.len() - k..]
                    .iter()
                    .zip(cur_words[..k].iter())
                    .all(|(a, b)| {
                        normalize_sentence_for_dedup(a) == normalize_sentence_for_dedup(b)
                    });
                if tail_match {
                    overlap_len = k;
                    break;
                }
            }
            if overlap_len > 0 {
                let remaining = cur_words[overlap_len..].join(" ");
                if normalize_sentence_for_dedup(&remaining).is_empty() {
                    continue;
                }
                seg.text = remaining;
            }
        }

        // Keep timestamps monotonic and give realistic duration if needed
        if let Some(prev) = cleaned.last() {
            if seg.start_sec < prev.start_sec {
                seg.start_sec = prev.end_sec.max(prev.start_sec);
            }
            if seg.end_sec <= seg.start_sec + 0.4 {
                let est = ((seg.text.split_whitespace().count().max(2) as f64) * 0.45)
                    .clamp(1.2, 8.0);
                seg.end_sec = seg.start_sec + est;
            }
        }

        seg.index = cleaned.len();
        cleaned.push(seg);
        if cleaned.len() >= 160 {
            break;
        }
    }

    cleaned
}

fn ends_with_terminal_punct(text: &str) -> bool {
    let trimmed = text
        .trim()
        .trim_end_matches(|c| c == '"' || c == '\'' || c == ')' || c == ']');
    trimmed.ends_with('.') || trimmed.ends_with('?') || trimmed.ends_with('!')
}

fn starts_lowercase_word(text: &str) -> bool {
    text.trim()
        .trim_start_matches(|c: char| c == '"' || c == '\'' || c == '(' || c == '[' || c == '-' || c == '—')
        .chars()
        .next()
        .map_or(false, |c| c.is_ascii_lowercase())
}

fn is_standalone_short_utterance(text: &str) -> bool {
    let norm = normalize_sentence_for_dedup(text);
    matches!(
        norm.as_str(),
        "yes"
            | "no"
            | "yeah"
            | "yep"
            | "nope"
            | "ok"
            | "okay"
            | "sure"
            | "right"
            | "exactly"
            | "really"
            | "hello"
            | "hi"
            | "hey"
            | "bye"
            | "goodbye"
            | "thanks"
            | "thank you"
            | "wait"
            | "stop"
            | "why"
            | "what"
            | "how"
            | "welcome"
            | "awesome"
            | "great"
            | "perfect"
            | "exactly right"
            | "of course"
            | "all right"
            | "let s go"
            | "lets go"
            | "good morning"
            | "good afternoon"
            | "good evening"
            | "good night"
    )
}

/// Merges mid-sentence fragments (e.g. a segment not ending in `.`/`?`/`!`, or a 1–3 word trailing
/// fragment split off from its parent sentence) and pads tight `end_sec` timestamps so the last
/// 1–2 spoken words are never cut off early.
fn merge_broken_fragments_and_refine_timings(
    raw: Vec<ListeningSegment>,
    max_duration: Option<f64>,
) -> Vec<ListeningSegment> {
    if raw.is_empty() {
        return raw;
    }

    // Pass 1: Merge mid-sentence splits and tiny trailing continuation fragments
    let mut merged: Vec<ListeningSegment> = Vec::with_capacity(raw.len());
    for seg in raw {
        if let Some(prev) = merged.last_mut() {
            let prev_words = prev.text.split_whitespace().count();
            let cur_words = seg.text.split_whitespace().count();
            let combined_words = prev_words + cur_words;
            let gap = seg.start_sec - prev.end_sec;

            let prev_incomplete = !ends_with_terminal_punct(&prev.text);
            let cur_starts_lower = starts_lowercase_word(&seg.text);
            let cur_is_tiny_tail =
                cur_words <= 3 && !is_standalone_short_utterance(&seg.text);

            let should_merge = combined_words <= 34
                && gap <= 2.5
                && (
                    // Previous segment clearly stopped mid-sentence without terminal punctuation
                    (prev_incomplete && (cur_words <= 8 || cur_starts_lower || gap <= 1.2))
                    // Current segment is a continuation starting in lowercase (e.g. "in the morning.")
                    || (cur_starts_lower && cur_words <= 6 && gap <= 1.5)
                    // Current segment is a tiny 1–3 word orphan right after previous sentence with tiny gap
                    || (cur_is_tiny_tail && prev_incomplete)
                );

            if should_merge {
                prev.text = format!("{} {}", prev.text.trim(), seg.text.trim());
                prev.end_sec = prev.end_sec.max(seg.end_sec);
                if !seg.translation.trim().is_empty() {
                    if prev.translation.trim().is_empty() {
                        prev.translation = seg.translation;
                    } else {
                        prev.translation =
                            format!("{} {}", prev.translation.trim(), seg.translation.trim());
                    }
                }
                continue;
            }
        }
        merged.push(seg);
    }

    // Pass 2: Smooth tight `end_sec` values (e.g. whole-second Gemini timestamps rounded down)
    let len = merged.len();
    for i in 0..len {
        merged[i].index = i;
        let next_start = if i + 1 < len {
            Some(merged[i + 1].start_sec)
        } else {
            None
        };

        let last_word = merged[i].text.split_whitespace().last().unwrap_or("");
        let tail_hint = estimate_word_spoken_sec(last_word);

        if let Some(ns) = next_start {
            let gap = ns - merged[i].end_sec;
            if gap > 0.05 && gap <= 0.95 {
                // Extend slightly into the trailing silence so whole-second rounding never clips the last word
                let ext = (gap * 0.65).clamp(0.15, tail_hint.min(0.55));
                merged[i].end_sec = (merged[i].end_sec + ext).min(ns - 0.05).max(merged[i].end_sec);
            }
        } else {
            // Final sentence in video: ensure generous tail so last word finishes
            merged[i].end_sec += 0.35;
        }

        if let Some(max_d) = max_duration {
            if merged[i].end_sec > max_d {
                merged[i].end_sec = max_d;
            }
        }

        if merged[i].end_sec < merged[i].start_sec + 0.8 {
            merged[i].end_sec = merged[i].start_sec + 0.8;
        }
        merged[i].start_sec = (merged[i].start_sec * 100.0).round() / 100.0;
        merged[i].end_sec = (merged[i].end_sec * 100.0).round() / 100.0;
    }

    merged
}

fn is_sentence_ender_with_next(token: &str, next_token: Option<&str>) -> bool {
    let stripped = token.trim_end_matches(|c| c == '"' || c == '\'' || c == ')' || c == ']');
    if stripped.ends_with('?') || stripped.ends_with('!') {
        return true;
    }
    if !stripped.ends_with('.') {
        return false;
    }
    // Ellipsis ("..." or ".."): do NOT split mid-thought if the next word continues in lowercase
    if stripped.ends_with("..") {
        if let Some(nt) = next_token {
            if starts_lowercase_word(nt) {
                return false;
            }
        }
    }
    // Numbered list item like "1.", "2.", "10."
    let without_dot = &stripped[..stripped.len() - 1];
    if !without_dot.is_empty() && without_dot.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    // Avoid splitting on common abbreviations like Mr., Dr., St., U.S., No., Inc., Jan.
    let lower = stripped.to_ascii_lowercase();
    let abbrevs = [
        "mr.", "mrs.", "ms.", "dr.", "prof.", "sr.", "jr.", "st.", "vs.", "etc.", "e.g.", "i.e.",
        "u.s.", "u.s.a.", "u.k.", "a.m.", "p.m.", "no.", "vol.", "ch.", "fig.", "inc.", "ltd.",
        "co.", "jan.", "feb.", "mar.", "apr.", "aug.", "sep.", "sept.", "oct.", "nov.", "dec.",
    ];
    if abbrevs.contains(&lower.as_str()) {
        return false;
    }
    // Single-letter initial like "J."
    if stripped.len() == 2 && stripped.chars().next().map_or(false, |c| c.is_ascii_alphabetic()) {
        return false;
    }
    true
}

fn extract_xml_attr<'a>(attrs: &'a str, name: &str) -> Option<&'a str> {
    let pattern = format!("{name}=\"");
    let pos = attrs.find(&pattern)? + pattern.len();
    let rest = &attrs[pos..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

/// Parses manual pasted captions: supports SRT/VTT timestamps OR plain line-by-line text,
/// and splits multi-sentence blocks cleanly by `.` / `?` / `!`.
pub fn parse_manual_transcript(raw: &str) -> Vec<ListeningSegment> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    let mut words: Vec<TimedWord> = Vec::new();

    if trimmed.contains("-->") {
        let blocks: Vec<&str> = trimmed.split("\n\n").collect();
        for block in blocks {
            let lines: Vec<&str> = block
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect();
            let Some(ts_pos) = lines.iter().position(|l| l.contains("-->")) else {
                continue;
            };
            let parts: Vec<&str> = lines[ts_pos].split("-->").collect();
            if parts.len() != 2 {
                continue;
            }
            let Some(start) = parse_timestamp_sec(parts[0]) else {
                continue;
            };
            let Some(end) = parse_timestamp_sec(parts[1]) else {
                continue;
            };
            let cleaned = clean_caption_text(&lines[ts_pos + 1..].join(" "));
            if !cleaned.is_empty() {
                let tokens: Vec<&str> = cleaned.split_whitespace().collect();
                push_interpolated_tokens(&mut words, &tokens, start, end.max(start + 1.0));
            }
        }
        if !words.is_empty() {
            return build_period_split_sentences(words);
        }
    }

    // Plain line-by-line format (supports optional "[mm:ss] text" or "mm:ss text" prefix)
    let mut raw_lines: Vec<(Option<f64>, String)> = Vec::new();
    for line in trimmed.lines() {
        let l = line.trim();
        if l.is_empty() {
            continue;
        }
        let (ts, text_part) = extract_leading_timestamp(l);
        let cleaned = clean_caption_text(text_part);
        if !cleaned.is_empty() {
            raw_lines.push((ts, cleaned));
        }
    }

    let mut auto_time = 0.0f64;
    for i in 0..raw_lines.len() {
        let (ts, ref text) = raw_lines[i];
        let tokens: Vec<&str> = text.split_whitespace().collect();
        let est_dur = ((tokens.len() as f64) * 0.45).clamp(2.0, 9.0);
        let start = ts.unwrap_or(auto_time);
        let next_ts = raw_lines.get(i + 1).and_then(|(t, _)| *t);
        let end = match next_ts {
            Some(nt) if nt > start + 0.5 && nt < start + 25.0 => nt,
            _ => start + est_dur,
        };
        auto_time = end;
        push_interpolated_tokens(&mut words, &tokens, start, end);
    }

    build_period_split_sentences(words)
}

fn extract_leading_timestamp(line: &str) -> (Option<f64>, &str) {
    let trimmed = line.trim();
    if let Some(rest) = trimmed.strip_prefix('[') {
        if let Some(close) = rest.find(']') {
            if let Some(sec) = parse_timestamp_sec(&rest[..close]) {
                return (Some(sec), rest[close + 1..].trim());
            }
        }
    }
    if let Some((first, rest)) = trimmed.split_once(' ') {
        if first.contains(':') {
            if let Some(sec) = parse_timestamp_sec(first) {
                return (Some(sec), rest.trim());
            }
        }
    }
    (None, trimmed)
}

fn parse_timestamp_sec(raw: &str) -> Option<f64> {
    let token = raw.trim().split_whitespace().next()?.replace(',', ".");
    let parts: Vec<&str> = token.split(':').collect();
    match parts.len() {
        2 => {
            let m: f64 = parts[0].parse().ok()?;
            let s: f64 = parts[1].parse().ok()?;
            Some(m * 60.0 + s)
        }
        3 => {
            let h: f64 = parts[0].parse().ok()?;
            let m: f64 = parts[1].parse().ok()?;
            let s: f64 = parts[2].parse().ok()?;
            Some(h * 3600.0 + m * 60.0 + s)
        }
        _ => None,
    }
}

fn clean_caption_text(raw: &str) -> String {
    let mut s = raw
        .replace('\n', " ")
        .replace('\r', " ")
        .replace('\u{200b}', "")
        .replace("♪", "")
        .replace(">>", " ");
    while let Some(open) = s.find('<') {
        if let Some(rel_close) = s[open..].find('>') {
            s.replace_range(open..open + rel_close + 1, "");
        } else {
            break;
        }
    }
    // Strip inline sound tags like [music], [applause], [laughter]
    while let Some(open) = s.find('[') {
        if let Some(rel_close) = s[open..].find(']') {
            s.replace_range(open..open + rel_close + 1, " ");
        } else {
            break;
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn decode_html_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&#x27;", "'")
}
