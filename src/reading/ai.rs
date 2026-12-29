use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::reading::{
    is_non_passage_line, ExplanationStep, ReadingExplanation, ReadingPassage, ReadingQuestion,
    ReadingQuestionGroup,
};

#[derive(Debug, Clone)]
pub struct GeneratedReadingPassage {
    pub title: String,
    pub subtitle: String,
    pub paragraphs: Vec<String>,
    pub groups: Vec<ReadingQuestionGroup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WordLookupResult {
    pub word: String,
    #[serde(default)]
    pub original: String,
    #[serde(default)]
    pub phonetic: String,
    #[serde(default)]
    pub part_of_speech: String,
    pub meaning_vi: String,
    #[serde(default)]
    pub general_meaning_vi: String,
    #[serde(default)]
    pub definition_en: String,
    #[serde(default)]
    pub example_en: String,
    #[serde(default)]
    pub example_vi: String,
}

async fn call_gemini_json(
    api_key: &str,
    model: &str,
    prompt: &str,
    temp: f64,
) -> Result<String, String> {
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
            "60",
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

fn format_numbered_passage(paragraphs: &[String]) -> String {
    paragraphs
        .iter()
        .enumerate()
        .map(|(i, p)| format!("[P{}] {}", i + 1, p))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn level_writing_guidelines(level: &str) -> &'static str {
    match level {
        "A2" => "CEFR A2 (Elementary): 4 short, clear paragraphs (~220-280 words total). Everyday concrete vocabulary, simple & compound sentences, clear chronological or factual flow.",
        "B1" => "CEFR B1 (Intermediate): 4-5 well-structured paragraphs (~320-400 words total). Standard intermediate vocabulary, clear topic sentences, mix of simple and complex clauses.",
        "B2" => "CEFR B2 (Upper-Intermediate): 5 rich paragraphs (~420-520 words total). Academic & journalistic vocabulary, clear arguments, examples, and contrasting viewpoints.",
        "C1" => "CEFR C1 (Advanced): 5-6 sophisticated academic paragraphs (~520-650 words total). Nuanced vocabulary, subtle implications, complex syntax, and IELTS Academic style.",
        "C2" => "CEFR C2 (Proficiency): 5-6 publication-grade analytical paragraphs (~600-750 words total). Precise idiomatic & academic lexis, layered argumentation, subtle tone and rhetorical nuance.",
        _ => "CEFR B1 (Intermediate): 4-5 well-structured paragraphs (~320-400 words total).",
    }
}

#[derive(Debug, Deserialize)]
struct GeneratedPassageJson {
    title: String,
    #[serde(default)]
    subtitle: String,
    paragraphs: Vec<String>,
    groups: Vec<GeneratedGroupJson>,
}

#[derive(Debug, Deserialize)]
struct GeneratedGroupsJson {
    groups: Vec<GeneratedGroupJson>,
}

#[derive(Debug, Deserialize)]
struct GeneratedGroupJson {
    title: String,
    #[serde(default)]
    instruction: String,
    questions: Vec<GeneratedQuestionJson>,
}

#[derive(Debug, Deserialize)]
struct GeneratedQuestionJson {
    kind: String,
    prompt: String,
    #[serde(default)]
    options: Vec<String>,
    answer: String,
    #[serde(default)]
    explanation: Option<ReadingExplanation>,
}

/// Generates a brand-new original English reading passage on `topic` at CEFR `level` (A2–C2),
/// strictly containing ONLY clean prose paragraphs, together with comprehension questions,
/// verified answers, and step-by-step Vietnamese explanations with verbatim evidence quotes.
pub async fn generate_reading_by_topic(
    api_key: &str,
    model: &str,
    topic: &str,
    level: &str,
) -> Result<GeneratedReadingPassage, String> {
    let level_guide = level_writing_guidelines(level);

    let prompt = format!(
        r#"You are an expert English reading author and IELTS test designer.
Write an original, engaging, factual English reading passage on the requested topic, tailored strictly to the requested CEFR level, AND create reading comprehension questions with step-by-step Vietnamese explanations.

TOPIC: "{topic}"
LEVEL: {level}
STYLE & LENGTH: {level_guide}

STRICT RULES FOR `paragraphs`:
- `paragraphs` MUST contain ONLY pure reading passage prose paragraphs!
- NEVER include the title, subheadings, author lines, test instructions, question prompts, footnotes, or `[P1]` prefixes inside `paragraphs`.
- Every element of `paragraphs` must be a complete, natural prose paragraph (at least 2-3 sentences).

QUESTION DESIGN (TOTAL 8 QUESTIONS in 2 GROUPS):
- Group 1 ("Questions 1–4"): 4 TRUE / FALSE / NOT GIVEN statements (`kind`: "tfng", `options`: ["TRUE", "FALSE", "NOT GIVEN"]). Must include at least one TRUE, one FALSE, and one NOT GIVEN.
- Group 2 ("Questions 5–8"): Mix of either:
  * 4 Fill-in-the-blank sentences (`kind`: "fill", `options`: [], containing `_____` where 1–2 exact words directly from the passage belong), OR
  * 4 Multiple Choice questions (`kind`: "mcq", 4 options without "A." prefix, `answer` is "A" / "B" / "C" / "D").
  For A2/B1 you may use `mcq` or `fill`; for B2/C1/C2 prefer `fill` (ONE OR TWO WORDS from the passage) or analytical `mcq`.

CRITICAL REQUIREMENT FOR EVERY QUESTION'S `explanation` (in Vietnamese):
- `answer_verified`: exact answer matching `answer`
- `keywords`: 2–3 key English phrases from the question
- `paragraph_index`: 0-based index of the paragraph in `paragraphs` containing the evidence (for NOT GIVEN, point to the closest related paragraph)
- `paragraph_label`: e.g. "Đoạn 2" (1-based)
- `evidence_quote`: EXACT VERBATIM substring (8–28 words) copied character-for-character from `paragraphs[paragraph_index]` so the UI can highlight it directly in yellow!
- `steps_vi`: EXACTLY 3 clear Vietnamese steps:
  1. `step_title`: "BƯỚC 1 · Xác định keyword trong câu hỏi", `detail_vi`: explain key terms & traps, `quote`: ""
  2. `step_title`: "BƯỚC 2 · Scan bài đọc tìm thông tin", `detail_vi`: identify which paragraph (`Đoạn k`) covers this idea, `quote`: exact verbatim `evidence_quote`
  3. `step_title`: "BƯỚC 3 · Đối chiếu nghĩa & chốt đáp án", `detail_vi`: compare paraphrase between question and passage to prove the answer, `quote`: ""
- `conclusion_vi`: 1 concise Vietnamese conclusion sentence.

Return ONLY valid JSON:
{{
  "title": "Engaging English Title",
  "subtitle": "Optional 1-sentence English lead-in summary",
  "paragraphs": [
    "First clean prose paragraph...",
    "Second clean prose paragraph..."
  ],
  "groups": [
    {{
      "title": "Questions 1–4",
      "instruction": "Do the following statements agree with the information given in the passage? Choose TRUE, FALSE, or NOT GIVEN.",
      "questions": [
        {{
          "kind": "tfng",
          "prompt": "...",
          "options": ["TRUE", "FALSE", "NOT GIVEN"],
          "answer": "TRUE",
          "explanation": {{
            "answer_verified": "TRUE",
            "keywords": ["..."],
            "paragraph_index": 0,
            "paragraph_label": "Đoạn 1",
            "evidence_quote": "exact verbatim substring from paragraph 0",
            "steps_vi": [
              {{ "step_title": "BƯỚC 1 · Xác định keyword trong câu hỏi", "detail_vi": "...", "quote": "" }},
              {{ "step_title": "BƯỚC 2 · Scan bài đọc tìm thông tin", "detail_vi": "...", "quote": "exact verbatim substring from paragraph 0" }},
              {{ "step_title": "BƯỚC 3 · Đối chiếu nghĩa & chốt đáp án", "detail_vi": "...", "quote": "" }}
            ],
            "conclusion_vi": "..."
          }}
        }}
      ]
    }}
  ]
}}"#
    );

    let json_text = call_gemini_json(api_key, model, &prompt, 0.5).await?;
    let parsed: GeneratedPassageJson = serde_json::from_str(&json_text)
        .map_err(|e| format!("Không đọc được bài đọc từ AI: {e}"))?;

    let paragraphs: Vec<String> = parsed
        .paragraphs
        .into_iter()
        .map(|p| clean_paragraph_text(&p))
        .filter(|p| p.len() >= 30 && !is_non_passage_line(p))
        .collect();

    if paragraphs.is_empty() {
        return Err("AI không tạo được đoạn văn hợp lệ. Hãy thử lại.".to_string());
    }

    let groups = normalize_generated_groups(parsed.groups, &paragraphs);
    if groups.is_empty() {
        return Err("AI không tạo được câu hỏi cho bài đọc. Hãy thử lại.".to_string());
    }

    let title = if parsed.title.trim().is_empty() {
        topic.trim().to_string()
    } else {
        parsed.title.trim().to_string()
    };

    Ok(GeneratedReadingPassage {
        title,
        subtitle: parsed.subtitle.trim().to_string(),
        paragraphs,
        groups,
    })
}

/// Generates IELTS-style reading comprehension questions WITH verified answers and
/// step-by-step Vietnamese explanations for any user-provided English passage.
pub async fn generate_questions_for_article(
    api_key: &str,
    model: &str,
    title: &str,
    level: &str,
    paragraphs: &[String],
) -> Result<Vec<ReadingQuestionGroup>, String> {
    let numbered_passage = format_numbered_passage(paragraphs);
    let q_total = if paragraphs.len() <= 2 { 6 } else { 8 };
    let half = q_total / 2;

    let prompt = format!(
        r#"You are an expert IELTS Reading teacher creating reading comprehension questions and step-by-step Vietnamese explanations from a learner's English passage.

PASSAGE TITLE: "{title}"
TARGET LEVEL: {level}
NUMBERED PARAGRAPHS (1-indexed [P1], [P2], ...):
{numbered_passage}

CREATE 2 QUESTION GROUPS (TOTAL {q_total} QUESTIONS, numbered 1 to {q_total}):
- Group 1 ("Questions 1–{half}"): {half} TRUE / FALSE / NOT GIVEN statements (`kind`: "tfng", `options`: ["TRUE", "FALSE", "NOT GIVEN"]). Include a mix of TRUE, FALSE, and at least one NOT GIVEN.
- Group 2 ("Questions {next}–{q_total}"): {rest} Fill-in-the-blank sentences (`kind`: "fill", `options`: [], containing `_____` where 1–2 exact words from the passage belong) OR Multiple Choice (`kind`: "mcq", 4 options without "A." prefix, answer is "A"/"B"/"C"/"D"). Prefer `fill` using ONE OR TWO WORDS directly from the passage!

CRITICAL REQUIREMENT FOR EVERY QUESTION:
Include a complete `explanation` object in Vietnamese with:
- `answer_verified`: exact answer
- `keywords`: 2–3 key phrases from the question
- `paragraph_index`: 0-based index of the paragraph containing the evidence
- `paragraph_label`: e.g. "Đoạn 2"
- `evidence_quote`: EXACT verbatim substring (8–28 words) copied character-for-character from that paragraph
- `steps_vi`: EXACTLY 3 Vietnamese steps:
  1. "BƯỚC 1 · Xác định keyword trong câu hỏi"
  2. "BƯỚC 2 · Scan bài đọc tìm thông tin" (with `quote` = exact `evidence_quote`)
  3. "BƯỚC 3 · Đối chiếu nghĩa & chốt đáp án"
- `conclusion_vi`: 1 concise Vietnamese sentence

Return ONLY valid JSON:
{{
  "groups": [
    {{
      "title": "Questions 1–{half}",
      "instruction": "Do the following statements agree with the information given in the passage? Choose TRUE, FALSE, or NOT GIVEN.",
      "questions": [
        {{
          "kind": "tfng",
          "prompt": "...",
          "options": ["TRUE", "FALSE", "NOT GIVEN"],
          "answer": "TRUE",
          "explanation": {{
            "answer_verified": "TRUE",
            "keywords": ["..."],
            "paragraph_index": 0,
            "paragraph_label": "Đoạn 1",
            "evidence_quote": "exact quote from passage",
            "steps_vi": [
              {{ "step_title": "BƯỚC 1 · Xác định keyword trong câu hỏi", "detail_vi": "...", "quote": "" }},
              {{ "step_title": "BƯỚC 2 · Scan bài đọc tìm thông tin", "detail_vi": "...", "quote": "exact quote from passage" }},
              {{ "step_title": "BƯỚC 3 · Đối chiếu nghĩa & chốt đáp án", "detail_vi": "...", "quote": "" }}
            ],
            "conclusion_vi": "..."
          }}
        }}
      ]
    }}
  ]
}}"#,
        next = half + 1,
        rest = q_total - half
    );

    let json_text = call_gemini_json(api_key, model, &prompt, 0.3).await?;
    let parsed: GeneratedGroupsJson = serde_json::from_str(&json_text)
        .map_err(|e| format!("Không đọc được bộ câu hỏi từ AI: {e}"))?;

    let groups = normalize_generated_groups(parsed.groups, paragraphs);
    if groups.is_empty() {
        return Err("AI không tạo được câu hỏi cho đoạn văn này.".to_string());
    }

    Ok(groups)
}

/// Analyzes / re-analyzes a single Reading question against the passage and produces a detailed
/// step-by-step explanation in Vietnamese (`BƯỚC 1 / BƯỚC 2 / BƯỚC 3`).
pub async fn explain_reading_question(
    api_key: &str,
    model: &str,
    passage: &ReadingPassage,
    question: &ReadingQuestion,
) -> Result<ReadingExplanation, String> {
    let numbered_passage = format_numbered_passage(&passage.paragraphs);
    let options_str = if question.options.is_empty() {
        "None (fill-in-the-blank / short answer)".to_string()
    } else {
        question
            .options
            .iter()
            .enumerate()
            .map(|(i, o)| {
                let letter = (b'A' + (i as u8)) as char;
                if question.kind == "mcq" {
                    format!("{letter}. {o}")
                } else {
                    o.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" | ")
    };

    let answer_context = if question.answer.trim().is_empty() {
        "Official Answer Key: NOT PROVIDED — determine the exact correct answer directly from the passage and return it in `answer_verified`!".to_string()
    } else {
        format!(
            "Official Answer Key: \"{}\" (explain clearly why this answer is correct and return it in `answer_verified`)",
            question.answer.trim()
        )
    };

    let prompt = format!(
        r#"You are an expert IELTS Reading teacher explaining how to solve a reading question step-by-step in clear Vietnamese, so the learner knows EXACTLY where in the passage the answer comes from.

PASSAGE TITLE: "{title}"
NUMBERED PARAGRAPHS (1-indexed [P1], [P2], ...):
{numbered_passage}

QUESTION #{qnum} (type: {qkind}):
Prompt: "{qprompt}"
Options: {options_str}
{answer_context}

INSTRUCTIONS:
1. Identify the 2-3 most important keywords in the question (`keywords`).
2. Find the exact paragraph `[Pk]` containing the evidence (`paragraph_index` = k - 1, 0-based integer).
3. Copy an EXACT VERBATIM substring (8–30 words) directly from that paragraph into `evidence_quote` so the UI can highlight it in yellow.
4. Write EXACTLY 3 clear Vietnamese steps in `steps_vi`:
   - Step 1 ("BƯỚC 1 · Xác định keyword trong câu hỏi")
   - Step 2 ("BƯỚC 2 · Scan bài đọc tìm thông tin", include exact `evidence_quote` in `quote`)
   - Step 3 ("BƯỚC 3 · Đối chiếu nghĩa & chốt đáp án")
5. Write a concise 1-sentence Vietnamese conclusion in `conclusion_vi`.

Return ONLY valid JSON:
{{
  "answer_verified": "TRUE",
  "keywords": ["keyword 1", "keyword 2"],
  "paragraph_index": 1,
  "paragraph_label": "Đoạn 2",
  "evidence_quote": "exact verbatim quote copied from paragraph",
  "steps_vi": [
    {{ "step_title": "BƯỚC 1 · Xác định keyword trong câu hỏi", "detail_vi": "...", "quote": "" }},
    {{ "step_title": "BƯỚC 2 · Scan bài đọc tìm thông tin", "detail_vi": "...", "quote": "exact verbatim quote copied from paragraph" }},
    {{ "step_title": "BƯỚC 3 · Đối chiếu nghĩa & chốt đáp án", "detail_vi": "...", "quote": "" }}
  ],
  "conclusion_vi": "..."
}}"#,
        title = passage.title,
        qnum = question.number,
        qkind = question.kind,
        qprompt = question.prompt,
    );

    let json_text = call_gemini_json(api_key, model, &prompt, 0.2).await?;
    let mut exp: ReadingExplanation = serde_json::from_str(&json_text)
        .map_err(|e| format!("Không đọc được phân tích từ AI: {e}"))?;

    if exp.answer_verified.trim().is_empty() {
        exp.answer_verified = question.answer.clone();
    }
    align_paragraph_index(&mut exp, &passage.paragraphs);

    Ok(exp)
}

#[derive(Debug, Deserialize)]
struct TranslationJson {
    translations: Vec<String>,
}

/// Translates every paragraph of a reading passage 1-to-1 into natural Vietnamese.
pub async fn translate_passage_vi(
    api_key: &str,
    model: &str,
    paragraphs: &[String],
) -> Result<Vec<String>, String> {
    let numbered = format_numbered_passage(paragraphs);
    let count = paragraphs.len();

    let prompt = format!(
        r#"Translate each numbered English paragraph below into natural, accurate Vietnamese for an English learner.
Return an array `translations` of EXACTLY {count} Vietnamese strings, aligned 1-to-1 with [P1]..[P{count}]. Do NOT include the `[P1]` prefix in the Vietnamese text.

{numbered}

Return ONLY valid JSON:
{{
  "translations": ["...", "..."]
}}"#
    );

    let json_text = call_gemini_json(api_key, model, &prompt, 0.2).await?;
    let parsed: TranslationJson = serde_json::from_str(&json_text)
        .map_err(|e| format!("Không đọc được bản dịch từ AI: {e}"))?;

    if parsed.translations.is_empty() {
        return Err("AI không trả về bản dịch.".to_string());
    }

    Ok(parsed.translations)
}

/// Looks up a selected English word or short phrase in the context of the reading passage,
/// returning IPA, part of speech, context-accurate Vietnamese meaning, English definition,
/// and a clean example sentence ready to save into the user's personal vocabulary deck.
pub async fn lookup_word_in_context(
    api_key: &str,
    model: &str,
    selected_text: &str,
    sentence_context: &str,
    passage_title: &str,
) -> Result<WordLookupResult, String> {
    let selected = selected_text.trim();
    let context = sentence_context.trim();
    let title = passage_title.trim();

    let prompt = format!(
        r#"You are an expert English-Vietnamese dictionary and vocabulary teacher helping a Vietnamese learner understand an English word or phrase selected from a reading passage.

PASSAGE TITLE: "{title}"
CONTEXT SENTENCE: "{context}"
SELECTED TEXT: "{selected}"

INSTRUCTIONS:
1. `word`: the clean base/dictionary form (lemma) if it's an inflected single word (e.g. "descended" -> "descend", "sculptures" -> "sculpture", "has fallen" -> "fall"), OR the clean phrase if it's a collocation/phrasal verb/idiom (e.g. "fall into disuse", "mind's eye"). Keep proper spelling in lowercase unless proper noun.
2. `phonetic`: standard IPA transcription in slashes (e.g. "/dɪˈsend/").
3. `part_of_speech`: one of "noun", "verb", "adj", "adv", "phrasal verb", "idiom", "phrase", "prep", "conjunction".
4. `meaning_vi`: concise, accurate Vietnamese meaning specifically matching how the word/phrase is used in the CONTEXT SENTENCE (e.g. "đi xuống, hạ xuống").
5. `general_meaning_vi`: 1 short line of other common meanings in Vietnamese ONLY if the word has a very common different meaning; otherwise "".
6. `definition_en`: short, clear English learner's definition (1 sentence, <= 18 words).
7. `example_en`: 1 natural, concise English example sentence using `word` (prefer a clean standalone sentence similar in sense to the context).
8. `example_vi`: natural Vietnamese translation of `example_en`.

Return ONLY valid JSON:
{{
  "word": "...",
  "phonetic": "/.../",
  "part_of_speech": "verb",
  "meaning_vi": "...",
  "general_meaning_vi": "",
  "definition_en": "...",
  "example_en": "...",
  "example_vi": "..."
}}"#
    );

    let json_text = call_gemini_json(api_key, model, &prompt, 0.15).await?;
    let mut result: WordLookupResult = serde_json::from_str(&json_text)
        .map_err(|e| format!("Không đọc được nghĩa từ vựng từ AI: {e}"))?;

    if result.word.trim().is_empty() {
        result.word = selected.to_string();
    } else {
        result.word = result.word.trim().to_string();
    }
    result.original = selected.to_string();
    result.phonetic = result.phonetic.trim().to_string();
    result.part_of_speech = result.part_of_speech.trim().to_lowercase();
    result.meaning_vi = result.meaning_vi.trim().to_string();
    result.general_meaning_vi = result.general_meaning_vi.trim().to_string();
    result.definition_en = result.definition_en.trim().to_string();
    result.example_en = result.example_en.trim().to_string();
    result.example_vi = result.example_vi.trim().to_string();

    Ok(result)
}

fn normalize_generated_groups(
    raw_groups: Vec<GeneratedGroupJson>,
    paragraphs: &[String],
) -> Vec<ReadingQuestionGroup> {
    let mut q_num = 0usize;
    let mut groups = Vec::new();
    for g in raw_groups {
        let mut qs = Vec::new();
        for q in g.questions {
            if q.prompt.trim().is_empty() {
                continue;
            }
            q_num += 1;
            let kind = match q.kind.trim().to_lowercase().as_str() {
                "tfng" => "tfng",
                "mcq" => "mcq",
                "select" => "select",
                _ => "fill",
            };
            let options = if kind == "tfng" && q.options.is_empty() {
                vec!["TRUE".into(), "FALSE".into(), "NOT GIVEN".into()]
            } else {
                q.options
            };
            let mut answer = q.answer.trim().to_string();
            if kind == "tfng" || kind == "mcq" {
                answer = answer.to_uppercase();
            }

            let explanation = q.explanation.map(|mut exp| {
                if exp.answer_verified.trim().is_empty() {
                    exp.answer_verified = answer.clone();
                }
                align_paragraph_index(&mut exp, paragraphs);
                exp
            });

            qs.push(ReadingQuestion {
                number: q_num,
                kind: kind.to_string(),
                prompt: q.prompt.trim().to_string(),
                options,
                answer,
                explanation,
            });
        }

        if !qs.is_empty() {
            let first = qs.first().map(|q| q.number).unwrap_or(1);
            let last = qs.last().map(|q| q.number).unwrap_or(first);
            let title = if g.title.trim().is_empty() {
                format!("Questions {first}–{last}")
            } else {
                g.title.trim().to_string()
            };
            groups.push(ReadingQuestionGroup {
                title,
                instruction: g.instruction.trim().to_string(),
                questions: qs,
            });
        }
    }
    groups
}

fn align_paragraph_index(exp: &mut ReadingExplanation, paragraphs: &[String]) {
    // Always verify quote match if possible so `📍 Vị trí trong bài` lands on the exact paragraph!
    if let Some(found) = find_paragraph_containing(paragraphs, &exp.evidence_quote) {
        exp.paragraph_index = Some(found);
    } else if let Some(idx) = exp.paragraph_index {
        if idx >= paragraphs.len() {
            exp.paragraph_index = None;
        }
    }
    if let Some(idx) = exp.paragraph_index {
        exp.paragraph_label = format!("Đoạn {}", idx + 1);
    }
}

fn find_paragraph_containing(paragraphs: &[String], quote: &str) -> Option<usize> {
    let q = quote
        .trim()
        .trim_matches(|c| matches!(c, '"' | '\'' | '“' | '”' | '.'))
        .to_lowercase();
    if q.len() < 8 {
        return None;
    }
    if let Some((i, _)) = paragraphs
        .iter()
        .enumerate()
        .find(|(_, p)| p.to_lowercase().contains(&q))
    {
        return Some(i);
    }
    let prefix: String = q.chars().take(35).collect();
    paragraphs
        .iter()
        .enumerate()
        .find(|(_, p)| p.to_lowercase().contains(&prefix))
        .map(|(i, _)| i)
}

fn clean_paragraph_text(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    // Strip accidental [P1] / Paragraph 1: prefixes if AI adds them
    if s.starts_with("[P") {
        if let Some(close) = s.find(']') {
            if close <= 5 {
                s = s[close + 1..].trim().to_string();
            }
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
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

#[allow(dead_code)]
fn _ensure_step_used(_s: ExplanationStep) {}
