pub mod ai;
pub mod store;
pub mod youtube;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListeningSegment {
    pub index: usize,
    pub start_sec: f64,
    pub end_sec: f64,
    pub text: String,
    #[serde(default)]
    pub translation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListeningLesson {
    pub id: Uuid,
    pub youtube_id: String,
    pub youtube_url: String,
    pub title: String,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub level: String,
    #[serde(default)]
    pub topic: String,
    #[serde(default)]
    pub is_custom: bool,
    pub segments: Vec<ListeningSegment>,
    #[serde(default)]
    pub completed_indices: Vec<usize>,
    pub created_at: DateTime<Utc>,
}

impl ListeningLesson {
    pub fn thumbnail_url(&self) -> String {
        format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", self.youtube_id)
    }

    pub fn segments_count(&self) -> usize {
        self.segments.len()
    }

    pub fn completed_count(&self) -> usize {
        self.completed_indices.len().min(self.segments.len())
    }

    pub fn progress_percent(&self) -> u8 {
        if self.segments.is_empty() {
            return 0;
        }
        ((self.completed_count() * 100) / self.segments.len()) as u8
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WordPronunciationFeedback {
    pub expected: String,
    #[serde(default)]
    pub heard: String,
    /// "correct" | "mispronounced" | "omitted"
    pub status: String,
    #[serde(default)]
    pub issue_vi: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShadowingAnalysis {
    pub score: u8,
    #[serde(default)]
    pub heard_full: String,
    #[serde(default)]
    pub summary_vi: String,
    #[serde(default)]
    pub words: Vec<WordPronunciationFeedback>,
    #[serde(default)]
    pub extra_words: Vec<String>,
    #[serde(default)]
    pub provider: String,
}
