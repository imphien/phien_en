pub mod ai;
pub mod store;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeakingTopic {
    pub id: String,
    pub name_vi: String,
    pub name_en: String,
    pub level: String,
    pub description: String,
    pub opening_en: String,
    pub opening_vi: String,
}

impl SpeakingTopic {
    pub fn level_badge_class(&self) -> &'static str {
        match self.level.as_str() {
            "A1" | "A1–A2" => "bg-[#fef3c7] text-[#92400e]",
            "A2" | "A2–B1" => "bg-[#dcfce7] text-[#166534]",
            "B1" | "B1–B2" => "bg-[#dbeafe] text-[#1e40af]",
            "B2" | "B2–C1" => "bg-[#ede9fe] text-[#5b21b6]",
            "C1" => "bg-[#ffe4e6] text-[#9f1239]",
            _ => "bg-[#f1f4f3] text-[#4b5a59]",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeakingCorrection {
    pub wrong: String,
    pub fix: String,
    /// "grammar" | "vocabulary" | "pronunciation"
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub explanation_vi: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeakingSuggestion {
    pub sentence_en: String,
    #[serde(default)]
    pub note_vi: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeacherTurnResponse {
    #[serde(default)]
    pub user_transcript: String,
    #[serde(default)]
    pub is_natural: bool,
    #[serde(default)]
    pub teacher_comment_vi: String,
    #[serde(default)]
    pub corrected_sentence: String,
    #[serde(default)]
    pub corrections: Vec<SpeakingCorrection>,
    #[serde(default)]
    pub suggestions: Vec<SpeakingSuggestion>,
    #[serde(default)]
    pub reply_en: String,
    #[serde(default)]
    pub reply_vi: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeakingMessage {
    /// "teacher" | "user"
    pub role: String,
    #[serde(default)]
    pub text_en: String,
    #[serde(default)]
    pub text_vi: String,
    #[serde(default)]
    pub is_natural: bool,
    #[serde(default)]
    pub teacher_comment_vi: String,
    #[serde(default)]
    pub corrected_sentence: String,
    #[serde(default)]
    pub corrections: Vec<SpeakingCorrection>,
    #[serde(default)]
    pub suggestions: Vec<SpeakingSuggestion>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeakingSession {
    pub id: Uuid,
    pub topic_name: String,
    #[serde(default)]
    pub topic_en: String,
    #[serde(default)]
    pub level: String,
    pub messages: Vec<SpeakingMessage>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl SpeakingSession {
    pub fn turns_count(&self) -> usize {
        self.messages.iter().filter(|m| m.role == "user").count()
    }

    pub fn last_preview(&self) -> String {
        self.messages
            .last()
            .map(|m| m.text_en.clone())
            .unwrap_or_default()
    }

    pub fn level_badge_class(&self) -> &'static str {
        match self.level.as_str() {
            "A1" | "A1–A2" => "bg-[#fef3c7] text-[#92400e]",
            "A2" | "A2–B1" => "bg-[#dcfce7] text-[#166534]",
            "B1" | "B1–B2" => "bg-[#dbeafe] text-[#1e40af]",
            "B2" | "B2–C1" => "bg-[#ede9fe] text-[#5b21b6]",
            "C1" => "bg-[#ffe4e6] text-[#9f1239]",
            _ => "bg-[#f1f4f3] text-[#4b5a59]",
        }
    }
}
