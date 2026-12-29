use serde::Deserialize;
use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::writing::{WritingEvaluation, WritingItem};

#[derive(Debug, Deserialize)]
struct GeneratedItemJson {
    #[serde(default)]
    speaker: String,
    vi: String,
    sample_en: String,
    #[serde(default)]
    hints: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct GeneratedLessonJson {
    items: Vec<GeneratedItemJson>,
}

async fn call_gemini_json(api_key: &str, model: &str, prompt: &str, temp: f64) -> Result<String, String> {
    let model_name = if model.trim().is_empty() {
        "gemini-3.5-flash-lite"
    } else {
        model.trim()
    };

    let payload = serde_json::json!({
        "contents": [
            {
                "role": "user",
                "parts": [{ "text": prompt }]
            }
        ],
        "generationConfig": {
            "temperature": temp,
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
            "55",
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
        .ok_or_else(|| "AI không trả về nội dung.".to_string())?;

    Ok(strip_fences(text_part).to_string())
}

/// Generates `count` consecutive Vietnamese sentences forming either a coherent
/// beginning-to-end paragraph/story (`"paragraph"`) or a natural 2-person conversation (`"dialogue"`).
pub async fn generate_writing_sentences(
    api_key: &str,
    model: &str,
    topic: &str,
    level: &str,
    count: usize,
    style: &str,
    avoid_previous_opening: Option<&str>,
) -> Result<Vec<WritingItem>, String> {
    let n = count.clamp(5, 15);
    let is_dialogue = style.eq_ignore_ascii_case("dialogue");

    let style_instructions = if is_dialogue {
        format!(
            r#"FORMAT: A COMPLETE, NATURAL 2-PERSON DIALOGUE (hội thoại có đầu có cuối) with exactly {n} consecutive turns!
- Pick 2 natural roles matching the topic (e.g. "Lan" & "Minh", or "Khách" & "Nhân viên", or "Ứng viên" & "Nhà tuyển dụng").
- Turn 1 must open the conversation naturally; middle turns develop the situation logically step by step; the final turn wraps up the conversation politely and completely.
- Every single turn MUST flow directly from the previous turn!
- Set "speaker" to the speaker's short Vietnamese role/name (e.g. "Khách", "Nhân viên")."#
        )
    } else {
        format!(
            r#"FORMAT: A SINGLE COHERENT PARAGRAPH / MINI-STORY (đoạn văn có mở đầu, diễn biến và kết thúc rõ ràng) split into exactly {n} consecutive sentences!
- Sentence 1 introduces the setting or main idea.
- Middle sentences connect smoothly with logical flow, details, and transitions (then, after that, however, because...).
- The final sentence gives a natural conclusion or reflection.
- Reading sentences 1 to {n} in order MUST read like one complete, smooth, unified passage — NOT disconnected random sentences!
- Set "speaker" to "" (empty string)."#
        )
    };

    let freshness_note = match avoid_previous_opening {
        Some(prev) if !prev.trim().is_empty() => format!(
            "\nIMPORTANT: The learner already practiced a previous version starting with: \"{}\". Create a COMPLETELY DIFFERENT scenario, angle, and fresh sentences!",
            prev.trim()
        ),
        _ => String::new(),
    };

    let prompt = format!(
        r#"You are an expert English writing teacher creating a Vietnamese-to-English sentence-by-sentence translation exercise.

Topic: "{topic}"
CEFR Level: {level}
Number of sentences: {n}
{style_instructions}{freshness_note}

REQUIREMENTS FOR EVERY ITEM:
- "speaker": role/name if dialogue, or "" if paragraph.
- "vi": natural Vietnamese sentence that connects smoothly to the previous sentence.
- "sample_en": clean, natural English translation at level {level} that also reads smoothly as part of the full passage/dialogue.
- "hints": array of EXACTLY 3 progressive hints:
  * Hint 1: grammar tense / sentence structure clue (in Vietnamese)
  * Hint 2: 2-3 key English vocabulary words/phrases needed (with short Vietnamese gloss)
  * Hint 3: first 2-3 words of the English sentence starter

Return ONLY valid JSON matching this schema:
{{
  "items": [
    {{
      "speaker": "",
      "vi": "...",
      "sample_en": "...",
      "hints": ["...", "...", "..."]
    }}
  ]
}}"#
    );

    let json_text = call_gemini_json(api_key, model, &prompt, 0.8).await?;
    let parsed: GeneratedLessonJson = serde_json::from_str(&json_text)
        .map_err(|e| format!("Không đọc được danh sách câu từ AI: {e}"))?;

    let items: Vec<WritingItem> = parsed
        .items
        .into_iter()
        .filter(|it| !it.vi.trim().is_empty() && !it.sample_en.trim().is_empty())
        .enumerate()
        .map(|(idx, it)| WritingItem {
            index: idx,
            speaker: if is_dialogue {
                it.speaker.trim().to_string()
            } else {
                String::new()
            },
            vi: it.vi.trim().to_string(),
            sample_en: it.sample_en.trim().to_string(),
            hints: it
                .hints
                .into_iter()
                .map(|h| h.trim().to_string())
                .filter(|h| !h.is_empty())
                .take(3)
                .collect(),
            user_answer: String::new(),
            last_evaluation: None,
        })
        .collect();

    if items.is_empty() {
        return Err("AI không tạo được câu luyện viết nào. Hãy thử lại.".to_string());
    }

    Ok(items)
}

/// Strictly evaluates and scores a learner's English translation of a Vietnamese sentence.
pub async fn evaluate_writing_translation(
    api_key: &str,
    model: &str,
    topic: &str,
    level: &str,
    vietnamese_prompt: &str,
    sample_en: &str,
    user_answer: &str,
) -> Result<WritingEvaluation, String> {
    let prompt = format!(
        r#"You are a strict, encouraging English Writing Teacher grading a Vietnamese learner's English translation.

Topic: "{topic}" (Level {level})
Vietnamese sentence to translate: "{vietnamese_prompt}"
Reference translation (one valid way, NOT the only valid way): "{sample_en}"
Learner's English translation: "{user_answer}"

GRADING RULES:
1. Accept ANY grammatically correct and natural English translation that accurately conveys the Vietnamese meaning — do NOT mark a valid phrasing wrong just because it differs from the reference!
2. Catch EVERY real mistake strictly:
   - "grammar": tense, subject-verb agreement, articles (a/an/the), prepositions, word order, plurals.
   - "vocabulary": wrong meaning, unnatural literal Vietlish translation, missing part of the Vietnamese meaning.
   - "spelling": misspelled words or missing capitalization/punctuation that harms clarity.
   - "naturalness": technically understandable but awkward phrasing.
3. For each mistake, add an entry to "corrections" with:
   - "wrong": exact wrong word/phrase from the learner's sentence
   - "fix": exact corrected word/phrase
   - "kind": "grammar" | "vocabulary" | "spelling" | "naturalness"
   - "explanation_vi": concise, crystal-clear Vietnamese explanation
4. Score strictly from 0 to 100:
   - 95-100: accurate, natural, zero errors
   - 80-94: accurate meaning with minor polish/article/punctuation issue
   - 60-79: understandable but has noticeable grammar/wording mistakes
   - 30-59: major grammar errors or missing important meaning
   - 0-29: off-topic, incomplete, or mostly incorrect
5. Set "is_correct" to true if score >= 85 and no major grammar/meaning errors.
6. Set "corrected_sentence" to the clean corrected version closest to the learner's own wording.
7. Write a concise Vietnamese feedback in "summary_vi".
8. Provide 1-2 natural/upgraded alternative translations in "alternatives" (`sentence_en` + `note_vi`).

Return ONLY valid JSON:
{{
  "score": 85,
  "is_correct": true,
  "summary_vi": "",
  "corrected_sentence": "",
  "corrections": [
    {{
      "wrong": "",
      "fix": "",
      "kind": "grammar",
      "explanation_vi": ""
    }}
  ],
  "alternatives": [
    {{
      "sentence_en": "",
      "note_vi": ""
    }}
  ]
}}"#
    );

    let json_text = call_gemini_json(api_key, model, &prompt, 0.2).await?;
    let mut eval: WritingEvaluation = serde_json::from_str(&json_text)
        .map_err(|e| format!("Không đọc được kết quả chấm điểm từ AI: {e}"))?;

    eval.score = eval.score.min(100);
    for c in &mut eval.corrections {
        c.kind = match c.kind.trim().to_ascii_lowercase().as_str() {
            "vocabulary" => "vocabulary".to_string(),
            "spelling" => "spelling".to_string(),
            "naturalness" => "naturalness".to_string(),
            _ => "grammar".to_string(),
        };
    }

    Ok(eval)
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
