use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::listening::{ShadowingAnalysis, WordPronunciationFeedback};

/// Analyzes the user's actual recorded audio against `target_text` using Gemini Multimodal Audio API.
/// Strictly instructed NOT to auto-correct or guess — reports exact mispronunciations & omissions.
pub async fn analyze_shadowing_with_gemini(
    api_key: &str,
    model: &str,
    target_text: &str,
    audio_base64: &str,
    mime_type: &str,
) -> Result<ShadowingAnalysis, String> {
    let model_name = if model.trim().is_empty() {
        "gemini-3.5-flash-lite"
    } else {
        model.trim()
    };

    let clean_mime = mime_type
        .split(';')
        .next()
        .unwrap_or("audio/webm")
        .trim();

    let prompt = format!(
        r#"You are a strict English pronunciation and shadowing evaluator for Vietnamese learners.
Target sentence the learner was supposed to say:
"{target_text}"

CRITICAL EVALUATION RULES — READ CAREFULLY:
1. Listen ONLY to the actual raw acoustic audio provided.
2. NEVER auto-correct, assume, or guess that the speaker said a target word just because it is in the target sentence!
3. If the audio is silent, noise-only, or unintelligible, return score 0, heard_full "", and mark EVERY target word as "omitted".
4. For EVERY word in the target sentence (in exact order), decide strictly:
   - "correct": clearly and accurately pronounced (acceptable natural US/UK accent).
   - "mispronounced": spoken with noticeable pronunciation error — e.g. wrong vowel/consonant sound (like /θ/ -> /s/ or /t/), dropped ending consonant (/s/, /t/, /d/, /k/, /ed/), wrong syllable stress, slurred/garbled pronunciation, or replaced by a different word. Set "heard" to what it ACTUALLY sounded like, and write a specific, concrete Vietnamese explanation in "issue_vi" telling the learner EXACTLY where the mistake is and how to fix it.
   - "omitted": the learner skipped or did not say this word at all. Set "heard" to "" and "issue_vi" to "Bỏ sót, chưa đọc từ này".
5. Set "heard_full" to a literal transcription of what you ACTUALLY heard (including mistakes/wrong words, never corrected).
6. List any extra/filler words not in the target sentence in "extra_words".
7. Compute "score" (integer 0-100) honestly based on accuracy (penalize omitted and mispronounced words strictly).
8. Write a concise, helpful Vietnamese summary in "summary_vi" pointing out the key mistakes to practice.

Return ONLY valid JSON matching this exact schema:
{{
  "score": 0,
  "heard_full": "",
  "summary_vi": "",
  "words": [
    {{
      "expected": "word",
      "heard": "what was actually heard",
      "status": "correct | mispronounced | omitted",
      "issue_vi": ""
    }}
  ],
  "extra_words": []
}}"#
    );

    let payload = serde_json::json!({
        "contents": [
            {
                "role": "user",
                "parts": [
                    { "text": prompt },
                    {
                        "inlineData": {
                            "mimeType": clean_mime,
                            "data": audio_base64
                        }
                    }
                ]
            }
        ],
        "generationConfig": {
            "temperature": 0.1,
            "responseMimeType": "application/json"
        }
    });

    let payload_str = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{model_name}:generateContent"
    );

    let mut child = Command::new("curl")
        .args([
            "-sS",
            "--max-time",
            "35",
            "-X",
            "POST",
            "-H",
            "Content-Type: application/json",
            "-H",
            &format!("x-goog-api-key: {api_key}"),
            "--data-binary",
            "@-",
            &url,
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("Không thể gọi API Gemini: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(payload_str.as_bytes())
            .await
            .map_err(|e| format!("Lỗi gửi dữ liệu âm thanh: {e}"))?;
    }

    let output = child
        .wait_with_output()
        .await
        .map_err(|e| format!("Lỗi nhận phản hồi Gemini: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Kết nối Gemini thất bại: {stderr}"));
    }

    let raw_resp = String::from_utf8(output.stdout)
        .map_err(|e| format!("Phản hồi không phải UTF-8: {e}"))?;
    let resp_json: Value = serde_json::from_str(&raw_resp)
        .map_err(|e| format!("Phản hồi Gemini không hợp lệ: {e}"))?;

    if let Some(err_msg) = resp_json.pointer("/error/message").and_then(Value::as_str) {
        return Err(format!("Lỗi từ Gemini API: {err_msg}"));
    }

    let text_part = extract_gemini_text_part(&resp_json)
        .ok_or_else(|| "Gemini không trả về kết quả phân tích.".to_string())?;

    let cleaned_json = strip_markdown_fences(text_part);
    let mut analysis: ShadowingAnalysis = serde_json::from_str(cleaned_json)
        .map_err(|e| format!("Không parse được JSON phân tích từ AI: {e}"))?;

    // Normalize status strings and attach provider label
    for w in &mut analysis.words {
        w.status = match w.status.trim().to_ascii_lowercase().as_str() {
            "correct" => "correct".to_string(),
            "omitted" | "missing" => "omitted".to_string(),
            _ => "mispronounced".to_string(),
        };
    }
    if analysis.words.is_empty() {
        analysis.words = fallback_word_list(target_text);
    }
    analysis.provider.clear();

    Ok(analysis)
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

fn strip_markdown_fences(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```json") {
        return rest.trim().trim_end_matches("```").trim();
    }
    if let Some(rest) = trimmed.strip_prefix("```") {
        return rest.trim().trim_end_matches("```").trim();
    }
    trimmed
}

fn fallback_word_list(target_text: &str) -> Vec<WordPronunciationFeedback> {
    target_text
        .split_whitespace()
        .map(|w| WordPronunciationFeedback {
            expected: w.to_string(),
            heard: String::new(),
            status: "omitted".to_string(),
            issue_vi: "Không nghe rõ từ này.".to_string(),
        })
        .collect()
}
