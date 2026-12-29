pub mod ai;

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

pub fn preset_topics() -> Vec<SpeakingTopic> {
    vec![
        SpeakingTopic {
            id: "daily-routine".to_string(),
            name_vi: "Thói quen hằng ngày".to_string(),
            name_en: "Daily Routine".to_string(),
            level: "A1–A2".to_string(),
            description: "Kể về lịch sinh hoạt buổi sáng, giờ làm việc, học tập và buổi tối."
                .to_string(),
            opening_en: "Hi! Let's practice talking about your daily routine. What do you usually do in the morning?".to_string(),
            opening_vi: "Chào bạn! Hãy cùng luyện nói về thói quen hằng ngày nhé. Buổi sáng bạn thường làm gì?".to_string(),
        },
        SpeakingTopic {
            id: "family-friends".to_string(),
            name_vi: "Gia đình & Bạn bè".to_string(),
            name_en: "Family & Friends".to_string(),
            level: "A1–A2".to_string(),
            description: "Giới thiệu các thành viên gia đình, bạn thân và hoạt động cuối tuần."
                .to_string(),
            opening_en: "Tell me a little about your family or close friends. Who do you spend the most time with?".to_string(),
            opening_vi: "Kể cho mình nghe một chút về gia đình hoặc bạn thân của bạn nhé. Bạn hay dành nhiều thời gian nhất với ai?".to_string(),
        },
        SpeakingTopic {
            id: "food-dining".to_string(),
            name_vi: "Ẩm thực & Ăn uống".to_string(),
            name_en: "Food & Dining".to_string(),
            level: "A2".to_string(),
            description: "Nói về món ăn yêu thích, nấu ăn ở nhà và trải nghiệm đi ăn ngoài."
                .to_string(),
            opening_en: "I love talking about food! What is your favorite dish, and do you prefer cooking at home or eating out?".to_string(),
            opening_vi: "Mình rất thích chủ đề ẩm thực! Món ăn yêu thích của bạn là gì, bạn thích tự nấu ở nhà hay đi ăn ngoài hơn?".to_string(),
        },
        SpeakingTopic {
            id: "hobbies-weekend".to_string(),
            name_vi: "Sở thích & Cuối tuần".to_string(),
            name_en: "Hobbies & Free Time".to_string(),
            level: "A2–B1".to_string(),
            description: "Chia sẻ cách thư giãn, phim ảnh, thể thao và kế hoạch cuối tuần."
                .to_string(),
            opening_en: "How do you usually spend your free time after a busy week?".to_string(),
            opening_vi: "Bạn thường dành thời gian rảnh sau một tuần bận rộn như thế nào?".to_string(),
        },
        SpeakingTopic {
            id: "travel".to_string(),
            name_vi: "Du lịch & Khám phá".to_string(),
            name_en: "Travel & Holidays".to_string(),
            level: "A2–B1".to_string(),
            description: "Kể về chuyến đi đáng nhớ, kế hoạch du lịch và văn hóa địa phương."
                .to_string(),
            opening_en: "If you could travel anywhere next month, where would you go and why?".to_string(),
            opening_vi: "Nếu tháng tới bạn có thể đi du lịch bất kỳ đâu, bạn sẽ chọn nơi nào và tại sao?".to_string(),
        },
        SpeakingTopic {
            id: "work-career".to_string(),
            name_vi: "Công việc & Công sở".to_string(),
            name_en: "Work & Career".to_string(),
            level: "B1".to_string(),
            description: "Mô tả công việc hiện tại, đồng nghiệp, dự án và mục tiêu nghề nghiệp."
                .to_string(),
            opening_en: "What do you currently do for work or study, and what part of it do you enjoy the most?".to_string(),
            opening_vi: "Hiện tại bạn đang làm công việc hay học ngành gì, và bạn thích điểm nào nhất?".to_string(),
        },
        SpeakingTopic {
            id: "job-interview".to_string(),
            name_vi: "Phỏng vấn xin việc".to_string(),
            name_en: "Job Interview".to_string(),
            level: "B1–B2".to_string(),
            description: "Luyện giới thiệu bản thân, điểm mạnh, kinh nghiệm và trả lời nhà tuyển dụng."
                .to_string(),
            opening_en: "Welcome to the interview! Could you briefly introduce yourself and tell me about your biggest strength?".to_string(),
            opening_vi: "Chào mừng bạn đến buổi phỏng vấn! Bạn có thể giới thiệu ngắn gọn về bản thân và điểm mạnh lớn nhất của mình không?".to_string(),
        },
        SpeakingTopic {
            id: "technology".to_string(),
            name_vi: "Công nghệ & Đời sống".to_string(),
            name_en: "Technology & AI".to_string(),
            level: "B2".to_string(),
            description: "Thảo luận về ảnh hưởng của smartphone, AI và công nghệ trong công việc."
                .to_string(),
            opening_en: "How has technology or AI changed the way you work and learn every day?".to_string(),
            opening_vi: "Công nghệ hay AI đã thay đổi cách bạn làm việc và học tập hằng ngày như thế nào?".to_string(),
        },
        SpeakingTopic {
            id: "ielts-speaking".to_string(),
            name_vi: "Luyện thi IELTS Speaking".to_string(),
            name_en: "IELTS Speaking".to_string(),
            level: "B2–C1".to_string(),
            description: "Trả lời mở rộng ý, dùng từ vựng học thuật và lập luận mạch lạc theo chuẩn IELTS."
                .to_string(),
            opening_en: "Let's practice IELTS Speaking! Do you think people today rely too much on their smartphones? Why or why not?".to_string(),
            opening_vi: "Cùng luyện IELTS Speaking nhé! Bạn có nghĩ mọi người ngày nay quá phụ thuộc vào điện thoại thông minh không? Tại sao?".to_string(),
        },
    ]
}
