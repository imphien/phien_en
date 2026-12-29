use serde_json::Value;

/// Returns active Gemini API key from environment / `.env`.
pub fn effective_gemini_key() -> Option<String> {
    std::env::var("GEMINI_API_KEY")
        .ok()
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
}

/// Returns configured Gemini model name (defaults to Free-Tier compatible `gemini-3.5-flash-lite`).
pub fn effective_gemini_model() -> String {
    std::env::var("GEMINI_MODEL")
        .ok()
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| "gemini-3.5-flash-lite".to_string())
}

/// Extracts the final non-thought text part from a Gemini `generateContent` JSON response.
pub fn extract_gemini_text_part(resp_json: &Value) -> Option<&str> {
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
        .or_else(|| {
            parts
                .iter()
                .rev()
                .find(|p| p.get("text").and_then(Value::as_str).is_some())
        })
        .and_then(|p| p.get("text"))
        .and_then(Value::as_str)
}

/// Strips optional Markdown code fences (```json ... ```) around a JSON payload.
pub fn strip_json_fences(raw: &str) -> &str {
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
