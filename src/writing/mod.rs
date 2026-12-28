pub mod ai;
pub mod store;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WritingCorrection {
    pub wrong: String,
    pub fix: String,
    /// "grammar" | "vocabulary" | "spelling" | "naturalness"
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub explanation_vi: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WritingAlternative {
    pub sentence_en: String,
    #[serde(default)]
    pub note_vi: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WritingEvaluation {
    pub score: u8,
    #[serde(default)]
    pub is_correct: bool,
    #[serde(default)]
    pub summary_vi: String,
    #[serde(default)]
    pub corrected_sentence: String,
    #[serde(default)]
    pub corrections: Vec<WritingCorrection>,
    #[serde(default)]
    pub alternatives: Vec<WritingAlternative>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WritingItem {
    pub index: usize,
    #[serde(default)]
    pub speaker: String,
    pub vi: String,
    pub sample_en: String,
    #[serde(default)]
    pub hints: Vec<String>,
    #[serde(default)]
    pub user_answer: String,
    #[serde(default)]
    pub last_evaluation: Option<WritingEvaluation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WritingLesson {
    pub id: Uuid,
    pub topic: String,
    #[serde(default)]
    pub level: String,
    /// "paragraph" | "dialogue"
    #[serde(default)]
    pub style: String,
    #[serde(default)]
    pub is_custom: bool,
    pub items: Vec<WritingItem>,
    pub created_at: DateTime<Utc>,
}

impl WritingLesson {
    pub fn style_label_vi(&self) -> &'static str {
        if self.style == "dialogue" {
            "Hội thoại"
        } else {
            "Đoạn văn"
        }
    }
    pub fn total_count(&self) -> usize {
        self.items.len()
    }

    pub fn completed_count(&self) -> usize {
        self.items
            .iter()
            .filter(|it| it.last_evaluation.is_some())
            .count()
    }

    pub fn progress_percent(&self) -> u8 {
        if self.items.is_empty() {
            return 0;
        }
        ((self.completed_count() * 100) / self.items.len()) as u8
    }

    pub fn average_score(&self) -> u8 {
        let scores: Vec<u32> = self
            .items
            .iter()
            .filter_map(|it| it.last_evaluation.as_ref().map(|e| e.score as u32))
            .collect();
        if scores.is_empty() {
            return 0;
        }
        (scores.iter().sum::<u32>() / scores.len() as u32) as u8
    }

    pub fn level_badge_class(&self) -> &'static str {
        match self.level.as_str() {
            "A1" => "bg-[#fef3c7] text-[#92400e]",
            "A2" => "bg-[#dcfce7] text-[#166534]",
            "B1" => "bg-[#dbeafe] text-[#1e40af]",
            "B2" => "bg-[#ede9fe] text-[#5b21b6]",
            "C1" => "bg-[#ffe4e6] text-[#9f1239]",
            _ => "bg-[#f1f4f3] text-[#4b5a59]",
        }
    }
}
