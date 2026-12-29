use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::speaking::{SpeakingMessage, TeacherTurnResponse};

/// Calls Gemini as a bilingual (Vietnamese + English) Speaking Coach.
/// Accepts either raw user audio (base64) or typed text, strictly catches grammar,
/// vocabulary, and pronunciation errors, explains them in Vietnamese, suggests richer
/// ways/ideas to speak, and continues the English conversation naturally.
pub async fn coach_speaking_turn(
    api_key: &str,
    model: &str,
    topic_name: &str,
    level: &str,
    history: &[SpeakingMessage],
    user_text: Option<&str>,
    audio_base64: Option<&str>,
    mime_type: Option<&str>,
) -> Result<TeacherTurnResponse, String> {
    let model_name = if model.trim().is_empty() {
        "gemini-3.5-flash-lite"
    } else {
        model.trim()
    };

    // Build compact recent conversation context (last 8 messages)
    let start_idx = history.len().saturating_sub(8);
    let mut history_lines = Vec::new();
    for msg in &history[start_idx..] {
        let speaker = if msg.role == "teacher" {
            "Teacher"
        } else {
            "Student"
        };
        if !msg.text_en.trim().is_empty() {
            history_lines.push(format!("{speaker}: {}", msg.text_en.trim()));
        }
    }
    let history_block = if history_lines.is_empty() {
        "(Cuộc hội thoại mới bắt đầu)".to_string()
    } else {
        history_lines.join("\n")
    };

    let has_audio = audio_base64.map_or(false, |a| !a.trim().is_empty());
    let input_instruction = if has_audio {
        "The student just answered using VOICE AUDIO attached below. First transcribe LITERALLY what the student actually said (DO NOT silently auto-correct grammar errors like 'went' -> 'go' or fix pronunciation mistakes!). Evaluate grammar, vocabulary, AND acoustic pronunciation errors strictly.".to_string()
    } else {
        let typed = user_text.unwrap_or("").trim();
        format!(
            "The student just typed this English answer:\n\"{typed}\"\nSet \"user_transcript\" to this exact text. Evaluate grammar, tense, word choice, prepositions, and naturalness strictly."
        )
    };

    let prompt = format!(
        r#"You are a dedicated, warm, sharp 1-on-1 English Speaking Teacher coaching a Vietnamese learner in a bilingual style (half English for real conversation, half Vietnamese for clear correction and coaching).

Topic: "{topic_name}" (Target level: {level})
Recent conversation:
{history_block}

{input_instruction}

STRICT TEACHING RULES:
1. NEVER ignore or gloss over mistakes! Catch EVERY error in:
   - "grammar" (e.g. tense like using 'went' instead of 'go' for daily routine, subject-verb agreement, missing articles/prepositions, word order)
   - "vocabulary" (unnatural word choice or Chinglish/Vietlish direct translation)
   - "pronunciation" (ONLY when audio is provided — e.g. dropped ending sounds /s/, /t/, /d/, mispronounced vowels/consonants, wrong stress). Never guess or auto-correct what the student actually said!
2. For each mistake, add an entry to "corrections":
   - "wrong": the exact wrong word/phrase the student used/said
   - "fix": the exact correct word/phrase
   - "kind": "grammar" | "vocabulary" | "pronunciation"
   - "explanation_vi": clear, friendly Vietnamese explanation of WHY it is wrong and HOW to fix it (e.g. "Bạn đang dùng sai thì ở 'went' (quá khứ). Khi nói về thói quen hằng ngày cần dùng hiện tại đơn 'go'.")
3. Set "is_natural" to true ONLY if there are 0 mistakes and the sentence sounds natural.
4. Set "corrected_sentence" to the clean, corrected English version of the student's own answer.
5. In "teacher_comment_vi", write a brief, encouraging Vietnamese teacher note summarizing what was good and what to pay attention to.
6. In "suggestions" (provide 2 to 3 items), help the student speak RICHER and MORE FLUENTLY:
   - Give upgraded natural English sentences/expressions they could use for this exact answer, plus extra ideas they could mention (e.g. adding time, reason, feeling, detail).
   - Each item has "sentence_en" (natural English) and "note_vi" (Vietnamese explanation/idea tip).
7. In "reply_en", respond naturally as their speaking partner/teacher in English (1-2 short natural sentences + 1 engaging follow-up question to keep the conversation flowing on topic).
8. In "reply_vi", provide a natural Vietnamese translation of "reply_en".
9. If audio is silent or unintelligible, set "user_transcript" to "", "teacher_comment_vi" to "Mình chưa nghe rõ bạn nói, bạn thử nói lại rõ hơn nhé!", empty corrections/suggestions, and repeat/rephrase the question in "reply_en".

Return ONLY valid JSON matching this exact schema:
{{
  "user_transcript": "",
  "is_natural": false,
  "teacher_comment_vi": "",
  "corrected_sentence": "",
  "corrections": [
    {{
      "wrong": "",
      "fix": "",
      "kind": "grammar",
      "explanation_vi": ""
    }}
  ],
  "suggestions": [
    {{
      "sentence_en": "",
      "note_vi": ""
    }}
  ],
  "reply_en": "",
  "reply_vi": ""
}}"#
    );

    let mut parts = vec![serde_json::json!({ "text": prompt })];
    if let Some(b64) = audio_base64.filter(|s| !s.trim().is_empty()) {
        let clean_mime = mime_type
            .unwrap_or("audio/webm")
            .split(';')
            .next()
            .unwrap_or("audio/webm")
            .trim();
        parts.push(serde_json::json!({
            "inlineData": {
                "mimeType": clean_mime,
                "data": b64
            }
        }));
    }

    let payload = serde_json::json!({
        "contents": [
            {
                "role": "user",
                "parts": parts
            }
        ],
        "generationConfig": {
            "temperature": 0.35,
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
        .map_err(|e| format!("Không thể kết nối AI: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(payload_str.as_bytes())
            .await
            .map_err(|e| format!("Lỗi gửi dữ liệu: {e}"))?;
    }

    let output = child
        .wait_with_output()
        .await
        .map_err(|e| format!("Lỗi nhận phản hồi: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Kết nối AI thất bại: {stderr}"));
    }

    let raw_resp = String::from_utf8(output.stdout)
        .map_err(|e| format!("Phản hồi không hợp lệ: {e}"))?;
    let resp_json: Value = serde_json::from_str(&raw_resp)
        .map_err(|e| format!("Không đọc được phản hồi AI: {e}"))?;

    if let Some(err_msg) = resp_json.pointer("/error/message").and_then(Value::as_str) {
        return Err(format!("Lỗi từ AI: {err_msg}"));
    }

    let text_part = extract_gemini_text_part(&resp_json)
        .ok_or_else(|| "AI không trả về nội dung phản hồi.".to_string())?;

    let cleaned = strip_fences(text_part);
    let mut parsed: TeacherTurnResponse = serde_json::from_str(cleaned)
        .map_err(|e| format!("Không đọc được JSON phản hồi từ AI: {e}"))?;

    if parsed.user_transcript.trim().is_empty() {
        if let Some(typed) = user_text {
            parsed.user_transcript = typed.trim().to_string();
        }
    }

    for c in &mut parsed.corrections {
        c.kind = match c.kind.trim().to_ascii_lowercase().as_str() {
            "pronunciation" => "pronunciation".to_string(),
            "vocabulary" => "vocabulary".to_string(),
            _ => "grammar".to_string(),
        };
    }

    Ok(parsed)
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

fn strip_fences(raw: &str) -> &str {
    let t = raw.trim();
    if let Some(rest) = t.strip_prefix("```json") {
        return rest.trim().trim_end_matches("```").trim();
    }
    if let Some(rest) = t.strip_prefix("```") {
        return rest.trim().trim_end_matches("```").trim();
    }
    t
}
