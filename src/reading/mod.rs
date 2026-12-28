pub mod ai;
pub mod store;

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExplanationStep {
    pub step_title: String,
    pub detail_vi: String,
    #[serde(default)]
    pub quote: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadingExplanation {
    #[serde(default)]
    pub answer_verified: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub paragraph_index: Option<usize>,
    #[serde(default)]
    pub paragraph_label: String,
    #[serde(default)]
    pub evidence_quote: String,
    #[serde(default)]
    pub steps_vi: Vec<ExplanationStep>,
    #[serde(default)]
    pub conclusion_vi: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadingQuestion {
    pub number: usize,
    /// "tfng" | "fill" | "select" | "mcq"
    pub kind: String,
    pub prompt: String,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub answer: String,
    #[serde(default)]
    pub explanation: Option<ReadingExplanation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadingQuestionGroup {
    pub title: String,
    #[serde(default)]
    pub instruction: String,
    pub questions: Vec<ReadingQuestion>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadingPassage {
    pub id: Uuid,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub topic: String,
    pub level: String,
    #[serde(default)]
    pub source_name: String,
    pub paragraphs: Vec<String>,
    #[serde(default)]
    pub paragraph_translations: Vec<String>,
    pub groups: Vec<ReadingQuestionGroup>,
    #[serde(default)]
    pub user_answers: HashMap<String, String>,
    #[serde(default)]
    pub submitted: bool,
    #[serde(default)]
    pub last_score: Option<usize>,
    pub created_at: DateTime<Utc>,
}

impl ReadingPassage {
    pub fn total_questions(&self) -> usize {
        self.groups.iter().map(|g| g.questions.len()).sum()
    }

    pub fn explained_count(&self) -> usize {
        self.groups
            .iter()
            .flat_map(|g| &g.questions)
            .filter(|q| q.explanation.is_some())
            .count()
    }

    pub fn paragraph_count(&self) -> usize {
        self.paragraphs.len()
    }

    pub fn first_question_number(&self) -> usize {
        self.groups
            .iter()
            .flat_map(|g| &g.questions)
            .map(|q| q.number)
            .min()
            .unwrap_or(1)
    }

    pub fn last_question_number(&self) -> usize {
        self.groups
            .iter()
            .flat_map(|g| &g.questions)
            .map(|q| q.number)
            .max()
            .unwrap_or(self.total_questions())
    }
}

/// Normalizes CEFR reading level strictly to A2, B1, B2, C1, or C2.
pub fn normalize_level(level: &str) -> String {
    match level.trim().to_uppercase().as_str() {
        "A2" => "A2".to_string(),
        "B1" => "B1".to_string(),
        "B2" => "B2".to_string(),
        "C1" => "C1".to_string(),
        "C2" => "C2".to_string(),
        _ => "B1".to_string(),
    }
}

/// Splits user-pasted text into clean prose paragraphs only (no empty lines,
/// no stray IELTS test instructions or numbering headers).
pub fn parse_clean_paragraphs(raw_text: &str) -> Vec<String> {
    let normalized = raw_text.replace("\r\n", "\n");
    let blocks: Vec<String> = if normalized.contains("\n\n") {
        normalized
            .split("\n\n")
            .map(|b| {
                b.lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    } else {
        normalized
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(ToString::to_string)
            .collect()
    };

    blocks
        .into_iter()
        .map(|b| b.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|b| b.len() >= 25 && !is_non_passage_line(b))
        .collect()
}

/// Detects common non-passage metadata/instruction lines that shouldn't appear
/// inside the reading passage itself.
pub fn is_non_passage_line(text: &str) -> bool {
    let low = text.trim().to_lowercase();
    low.starts_with("reading passage")
        || low.starts_with("you should spend about")
        || low.starts_with("questions ")
        || low.starts_with("do the following statements")
        || low.starts_with("this is ielts")
        || low.starts_with("in boxes ")
        || low.starts_with("choose the correct")
        || low.starts_with("complete the sentences")
        || low.starts_with("write no more than")
        || low.ends_with("true false not given")
        || low.ends_with("yes no not given")
}

/// Checks if a learner's answer matches the official answer key.
pub fn is_answer_correct(expected_raw: &str, user_raw: &str) -> bool {
    let user = normalize_answer(user_raw);
    if user.is_empty() {
        return false;
    }
    let expected_trimmed = expected_raw.trim();
    if expected_trimmed.is_empty() {
        return false;
    }

    let variants: Vec<&str> = expected_trimmed
        .split(['/', '|'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();

    if variants.is_empty() {
        return normalize_answer(expected_trimmed) == user;
    }

    for v in variants {
        let norm_v = normalize_answer(v);
        if norm_v == user {
            return true;
        }
        if (norm_v == "true" && user == "t")
            || (norm_v == "false" && user == "f")
            || (norm_v == "not given" && (user == "ng" || user == "notgiven"))
            || (norm_v == "yes" && user == "y")
            || (norm_v == "no" && user == "n")
        {
            return true;
        }
    }

    false
}

fn normalize_answer(raw: &str) -> String {
    raw.trim()
        .to_lowercase()
        .replace(['’', '\'', '"', '.', ',', ';', ':', '?', '!', '(', ')'], "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
