use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::{DbOp, DbWriter};
use crate::error::AppError;
use crate::speaking::{SpeakingMessage, SpeakingSession, SpeakingTopic};

#[derive(Debug, Default, Serialize, Deserialize)]
struct SpeakingStoreData {
    version: u32,
    sessions: Vec<SpeakingSession>,
}

#[derive(Debug, Clone)]
pub struct SpeakingStore {
    sessions: Arc<RwLock<Vec<SpeakingSession>>>,
    path: Option<PathBuf>,
    db: Option<DbWriter>,
}

impl SpeakingStore {
    pub fn in_memory() -> Self {
        Self {
            sessions: Arc::new(RwLock::new(Vec::new())),
            path: None,
            db: None,
        }
    }

    pub fn from_db(loaded: Vec<SpeakingSession>, writer: DbWriter) -> Self {
        Self {
            sessions: Arc::new(RwLock::new(loaded)),
            path: None,
            db: Some(writer),
        }
    }

    pub fn open_or_create(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let sessions = if path.exists() {
            fs::read_to_string(&path)
                .ok()
                .and_then(|raw| serde_json::from_str::<SpeakingStoreData>(&raw).ok())
                .map(|d| d.sessions)
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        Self {
            sessions: Arc::new(RwLock::new(sessions)),
            path: Some(path),
            db: None,
        }
    }

    fn persist(&self) {
        let Some(path) = self.path.as_ref() else {
            return;
        };
        let snapshot = {
            let guard = self.sessions.read().expect("speaking RwLock poisoned");
            SpeakingStoreData {
                version: 1,
                sessions: guard.clone(),
            }
        };
        if let Err(err) = write_json_atomic(path, &snapshot) {
            tracing::error!("Không thể lưu lịch sử luyện nói ra {}: {err}", path.display());
        }
    }

    pub fn preset_topics(&self) -> Vec<SpeakingTopic> {
        vec![
            SpeakingTopic {
                id: "daily-routine".to_string(),
                name_vi: "Thói quen hằng ngày".to_string(),
                name_en: "Daily Routine".to_string(),
                level: "A1–A2".to_string(),
                description: "Kể về lịch sinh hoạt buổi sáng, giờ làm việc, học tập và buổi tối.".to_string(),
                opening_en: "Hi! Let's practice talking about your daily routine. What do you usually do in the morning?".to_string(),
                opening_vi: "Chào bạn! Hãy cùng luyện nói về thói quen hằng ngày nhé. Buổi sáng bạn thường làm gì?".to_string(),
            },
            SpeakingTopic {
                id: "family-friends".to_string(),
                name_vi: "Gia đình & Bạn bè".to_string(),
                name_en: "Family & Friends".to_string(),
                level: "A1–A2".to_string(),
                description: "Giới thiệu các thành viên gia đình, bạn thân và hoạt động cuối tuần.".to_string(),
                opening_en: "Tell me a little about your family or close friends. Who do you spend the most time with?".to_string(),
                opening_vi: "Kể cho mình nghe một chút về gia đình hoặc bạn thân của bạn nhé. Bạn hay dành nhiều thời gian nhất với ai?".to_string(),
            },
            SpeakingTopic {
                id: "food-dining".to_string(),
                name_vi: "Ẩm thực & Ăn uống".to_string(),
                name_en: "Food & Dining".to_string(),
                level: "A2".to_string(),
                description: "Nói về món ăn yêu thích, nấu ăn ở nhà và trải nghiệm đi ăn ngoài.".to_string(),
                opening_en: "I love talking about food! What is your favorite dish, and do you prefer cooking at home or eating out?".to_string(),
                opening_vi: "Mình rất thích chủ đề ẩm thực! Món ăn yêu thích của bạn là gì, bạn thích tự nấu ở nhà hay đi ăn ngoài hơn?".to_string(),
            },
            SpeakingTopic {
                id: "hobbies-weekend".to_string(),
                name_vi: "Sở thích & Cuối tuần".to_string(),
                name_en: "Hobbies & Free Time".to_string(),
                level: "A2–B1".to_string(),
                description: "Chia sẻ cách thư giãn, phim ảnh, thể thao và kế hoạch cuối tuần.".to_string(),
                opening_en: "How do you usually spend your free time after a busy week?".to_string(),
                opening_vi: "Bạn thường dành thời gian rảnh sau một tuần bận rộn như thế nào?".to_string(),
            },
            SpeakingTopic {
                id: "travel".to_string(),
                name_vi: "Du lịch & Khám phá".to_string(),
                name_en: "Travel & Holidays".to_string(),
                level: "A2–B1".to_string(),
                description: "Kể về chuyến đi đáng nhớ, kế hoạch du lịch và văn hóa địa phương.".to_string(),
                opening_en: "If you could travel anywhere next month, where would you go and why?".to_string(),
                opening_vi: "Nếu tháng tới bạn có thể đi du lịch bất kỳ đâu, bạn sẽ chọn nơi nào và tại sao?".to_string(),
            },
            SpeakingTopic {
                id: "work-career".to_string(),
                name_vi: "Công việc & Công sở".to_string(),
                name_en: "Work & Career".to_string(),
                level: "B1".to_string(),
                description: "Mô tả công việc hiện tại, đồng nghiệp, dự án và mục tiêu nghề nghiệp.".to_string(),
                opening_en: "What do you currently do for work or study, and what part of it do you enjoy the most?".to_string(),
                opening_vi: "Hiện tại bạn đang làm công việc hay học ngành gì, và bạn thích điểm nào nhất?".to_string(),
            },
            SpeakingTopic {
                id: "job-interview".to_string(),
                name_vi: "Phỏng vấn xin việc".to_string(),
                name_en: "Job Interview".to_string(),
                level: "B1–B2".to_string(),
                description: "Luyện giới thiệu bản thân, điểm mạnh, kinh nghiệm và trả lời nhà tuyển dụng.".to_string(),
                opening_en: "Welcome to the interview! Could you briefly introduce yourself and tell me about your biggest strength?".to_string(),
                opening_vi: "Chào mừng bạn đến buổi phỏng vấn! Bạn có thể giới thiệu ngắn gọn về bản thân và điểm mạnh lớn nhất của mình không?".to_string(),
            },
            SpeakingTopic {
                id: "technology".to_string(),
                name_vi: "Công nghệ & Đời sống".to_string(),
                name_en: "Technology & AI".to_string(),
                level: "B2".to_string(),
                description: "Thảo luận về ảnh hưởng của smartphone, AI và công nghệ trong công việc.".to_string(),
                opening_en: "How has technology or AI changed the way you work and learn every day?".to_string(),
                opening_vi: "Công nghệ hay AI đã thay đổi cách bạn làm việc và học tập hằng ngày như thế nào?".to_string(),
            },
            SpeakingTopic {
                id: "ielts-speaking".to_string(),
                name_vi: "Luyện thi IELTS Speaking".to_string(),
                name_en: "IELTS Speaking".to_string(),
                level: "B2–C1".to_string(),
                description: "Trả lời mở rộng ý, dùng từ vựng học thuật và lập luận mạch lạc theo chuẩn IELTS.".to_string(),
                opening_en: "Let's practice IELTS Speaking! Do you think people today rely too much on their smartphones? Why or why not?".to_string(),
                opening_vi: "Cùng luyện IELTS Speaking nhé! Bạn có nghĩ mọi người ngày nay quá phụ thuộc vào điện thoại thông minh không? Tại sao?".to_string(),
            },
        ]
    }

    pub fn list_sessions(&self) -> Vec<SpeakingSession> {
        let guard = self.sessions.read().expect("speaking RwLock poisoned");
        let mut list = guard.clone();
        list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        list
    }

    pub fn get_session(&self, id: Uuid) -> Result<SpeakingSession, AppError> {
        let guard = self.sessions.read().expect("speaking RwLock poisoned");
        guard
            .iter()
            .find(|s| s.id == id)
            .cloned()
            .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy phiên luyện nói {id}")))
    }

    pub fn create_session(
        &self,
        topic_name: String,
        topic_en: String,
        level: String,
        opening_en: String,
        opening_vi: String,
    ) -> SpeakingSession {
        let now = Utc::now();
        let session = SpeakingSession {
            id: Uuid::new_v4(),
            topic_name,
            topic_en,
            level,
            messages: vec![SpeakingMessage {
                role: "teacher".to_string(),
                text_en: opening_en,
                text_vi: opening_vi,
                is_natural: true,
                teacher_comment_vi: String::new(),
                corrected_sentence: String::new(),
                corrections: Vec::new(),
                suggestions: Vec::new(),
                created_at: now,
            }],
            created_at: now,
            updated_at: now,
        };

        {
            let mut guard = self.sessions.write().expect("speaking RwLock poisoned");
            guard.insert(0, session.clone());
        }
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::InsertSpeakingSession {
                user_id: db.user_id(),
                session: session.clone(),
            });
        }
        self.persist();
        session
    }

    pub fn append_turn(
        &self,
        session_id: Uuid,
        user_msg: SpeakingMessage,
        teacher_msg: SpeakingMessage,
    ) -> Result<(), AppError> {
        let (start_turn_order, updated_at) = {
            let mut guard = self.sessions.write().expect("speaking RwLock poisoned");
            let session = guard
                .iter_mut()
                .find(|s| s.id == session_id)
                .ok_or_else(|| {
                    AppError::NotFound(format!("Không tìm thấy phiên luyện nói {session_id}"))
                })?;
            let start_order = session.messages.len();
            session.messages.push(user_msg.clone());
            session.messages.push(teacher_msg.clone());
            let now = Utc::now();
            session.updated_at = now;
            (start_order, now)
        };
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::AppendSpeakingTurn {
                session_id,
                start_turn_order,
                user_msg,
                teacher_msg,
                updated_at,
            });
        }
        self.persist();
        Ok(())
    }

    pub fn delete_session(&self, id: Uuid) -> Result<(), AppError> {
        {
            let mut guard = self.sessions.write().expect("speaking RwLock poisoned");
            let before = guard.len();
            guard.retain(|s| s.id != id);
            if guard.len() == before {
                return Err(AppError::NotFound(format!(
                    "Không tìm thấy phiên luyện nói {id}"
                )));
            }
        }
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::DeleteSpeakingSession {
                user_id: db.user_id(),
                session_id: id,
            });
        }
        self.persist();
        Ok(())
    }
}

fn write_json_atomic<T: Serialize>(path: &Path, data: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let json = serde_json::to_string_pretty(data).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok(())
}
