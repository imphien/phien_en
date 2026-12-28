use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::{DbOp, DbWriter};
use crate::error::AppError;
use crate::listening::{ListeningLesson, ListeningSegment};

#[derive(Debug, Default, Serialize, Deserialize)]
struct ListeningStoreData {
    version: u32,
    lessons: Vec<ListeningLesson>,
}

#[derive(Debug, Clone)]
pub struct ListeningStore {
    lessons: Arc<RwLock<Vec<ListeningLesson>>>,
    lessons_path: Option<PathBuf>,
    db: Option<DbWriter>,
}

impl ListeningStore {
    pub fn in_memory() -> Self {
        Self {
            lessons: Arc::new(RwLock::new(build_starter_lessons())),
            lessons_path: None,
            db: None,
        }
    }

    pub fn from_db(loaded: Vec<ListeningLesson>, writer: DbWriter) -> Self {
        let lessons = if loaded.is_empty() {
            let starters = build_starter_lessons();
            for l in &starters {
                writer.send(DbOp::UpsertListeningLesson {
                    user_id: writer.user_id(),
                    lesson: l.clone(),
                });
            }
            starters
        } else {
            loaded
        };
        Self {
            lessons: Arc::new(RwLock::new(lessons)),
            lessons_path: None,
            db: Some(writer),
        }
    }

    pub fn open_or_seed(lessons_path: impl Into<PathBuf>) -> Self {
        let lessons_path = lessons_path.into();

        let lessons = if lessons_path.exists() {
            fs::read_to_string(&lessons_path)
                .ok()
                .and_then(|raw| serde_json::from_str::<ListeningStoreData>(&raw).ok())
                .map(|d| d.lessons)
                .filter(|v| !v.is_empty())
                .unwrap_or_else(build_starter_lessons)
        } else {
            build_starter_lessons()
        };

        let store = Self {
            lessons: Arc::new(RwLock::new(lessons)),
            lessons_path: Some(lessons_path),
            db: None,
        };
        store.persist_lessons();
        store
    }

    fn persist_lessons(&self) {
        let Some(path) = self.lessons_path.as_ref() else {
            return;
        };
        let snapshot = {
            let guard = self.lessons.read().expect("listening lessons RwLock poisoned");
            ListeningStoreData {
                version: 1,
                lessons: guard.clone(),
            }
        };
        if let Err(err) = write_json_atomic(path, &snapshot) {
            tracing::error!("Không thể lưu bài luyện nghe ra {}: {err}", path.display());
        }
    }

    pub fn list_lessons(&self, query: &str, level: &str) -> Vec<ListeningLesson> {
        let guard = self.lessons.read().expect("listening lessons RwLock poisoned");
        let q = query.trim().to_lowercase();
        let lvl = level.trim().to_ascii_uppercase();

        let mut list: Vec<ListeningLesson> = guard
            .iter()
            .filter(|l| {
                if !lvl.is_empty() && l.level.to_ascii_uppercase() != lvl {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                l.title.to_lowercase().contains(&q)
                    || l.channel.to_lowercase().contains(&q)
                    || l.topic.to_lowercase().contains(&q)
                    || l.level.to_lowercase().contains(&q)
            })
            .cloned()
            .collect();

        // Custom user lessons first (newest first), then starter lessons
        list.sort_by(|a, b| {
            b.is_custom
                .cmp(&a.is_custom)
                .then_with(|| b.created_at.cmp(&a.created_at))
        });
        list
    }

    pub fn get_lesson(&self, id: Uuid) -> Result<ListeningLesson, AppError> {
        let guard = self.lessons.read().expect("listening lessons RwLock poisoned");
        guard
            .iter()
            .find(|l| l.id == id)
            .cloned()
            .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy bài luyện nghe {id}")))
    }

    pub fn add_lesson(&self, lesson: ListeningLesson) -> ListeningLesson {
        {
            let mut guard = self.lessons.write().expect("listening lessons RwLock poisoned");
            guard.insert(0, lesson.clone());
        }
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::UpsertListeningLesson {
                user_id: db.user_id(),
                lesson: lesson.clone(),
            });
        }
        self.persist_lessons();
        lesson
    }

    pub fn delete_lesson(&self, id: Uuid) -> Result<(), AppError> {
        {
            let mut guard = self.lessons.write().expect("listening lessons RwLock poisoned");
            let before = guard.len();
            guard.retain(|l| l.id != id);
            if guard.len() == before {
                return Err(AppError::NotFound(format!(
                    "Không tìm thấy bài luyện nghe {id}"
                )));
            }
        }
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::DeleteListeningLesson {
                user_id: db.user_id(),
                lesson_id: id,
            });
        }
        self.persist_lessons();
        Ok(())
    }

    pub fn mark_segment_completed(&self, lesson_id: Uuid, seg_index: usize) -> Result<usize, AppError> {
        let completed_count = {
            let mut guard = self.lessons.write().expect("listening lessons RwLock poisoned");
            let lesson = guard
                .iter_mut()
                .find(|l| l.id == lesson_id)
                .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy bài luyện nghe {lesson_id}")))?;
            if seg_index < lesson.segments.len() && !lesson.completed_indices.contains(&seg_index) {
                lesson.completed_indices.push(seg_index);
                lesson.completed_indices.sort_unstable();
            }
            lesson.completed_indices.len()
        };
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::MarkListeningSegment {
                lesson_id,
                segment_index: seg_index,
            });
        }
        self.persist_lessons();
        Ok(completed_count)
    }

    /// Returns active Gemini API key from environment / `.env`.
    pub fn effective_gemini_key(&self) -> Option<String> {
        std::env::var("GEMINI_API_KEY")
            .ok()
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty())
    }

    pub fn effective_gemini_model(&self) -> String {
        std::env::var("GEMINI_MODEL")
            .ok()
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| "gemini-3.5-flash-lite".to_string())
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

fn build_starter_lessons() -> Vec<ListeningLesson> {
    let now = Utc::now();

    vec![
        ListeningLesson {
            id: Uuid::new_v4(),
            youtube_id: "UNP03fDSj1U".to_string(),
            youtube_url: "https://www.youtube.com/watch?v=UNP03fDSj1U".to_string(),
            title: "Try something new for 30 days — Matt Cutts (TED)".to_string(),
            channel: "TED".to_string(),
            level: "A2".to_string(),
            topic: "Thói quen".to_string(),
            is_custom: false,
            completed_indices: Vec::new(),
            created_at: now - Duration::days(3),
            segments: vec![
                (11.0, 16.5, "A few years ago, I felt like I was stuck in a rut.", "Vài năm trước, tôi cảm thấy mình đang bị mắc kẹt trong lối mòn."),
                (16.5, 22.0, "So I decided to follow in the footsteps of the great American philosopher, Morgan Spurlock.", "Vì vậy tôi quyết định đi theo bước chân của triết gia Mỹ vĩ đại, Morgan Spurlock."),
                (22.0, 26.5, "And try something new for 30 days.", "Và thử làm một điều mới mẻ trong suốt 30 ngày."),
                (26.5, 31.5, "The idea is actually pretty simple.", "Ý tưởng này thực ra khá đơn giản."),
                (31.5, 37.5, "Think about something you have always wanted to add to your life and try it for the next 30 days.", "Hãy nghĩ về điều gì đó bạn luôn muốn thêm vào cuộc sống và thử làm nó trong 30 ngày tới."),
                (37.5, 44.5, "It turns out 30 days is just about the right amount of time to add a new habit or subtract a habit.", "Hóa ra 30 ngày là khoảng thời gian vừa đủ để tạo một thói quen mới hoặc bỏ đi một thói quen cũ."),
                (48.0, 54.0, "There are a few things I learned while doing these 30-day challenges.", "Có một vài điều tôi học được khi thực hiện các thử thách 30 ngày này."),
                (54.0, 61.0, "The first was, instead of the months flying by forgotten, the time was much more memorable.", "Điều đầu tiên là, thay vì tháng ngày trôi qua rồi bị lãng quên, thời gian trở nên đáng nhớ hơn nhiều."),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (s, e, t, tr))| ListeningSegment {
                index: i,
                start_sec: s,
                end_sec: e,
                text: t.to_string(),
                translation: tr.to_string(),
            })
            .collect(),
        },
        ListeningLesson {
            id: Uuid::new_v4(),
            youtube_id: "UF8uR6Z6KLc".to_string(),
            youtube_url: "https://www.youtube.com/watch?v=UF8uR6Z6KLc".to_string(),
            title: "Steve Jobs' 2005 Stanford Commencement Address".to_string(),
            channel: "Stanford".to_string(),
            level: "B1".to_string(),
            topic: "Cảm hứng".to_string(),
            is_custom: false,
            completed_indices: Vec::new(),
            created_at: now - Duration::days(2),
            segments: vec![
                (14.0, 20.5, "I am honored to be with you today at your commencement from one of the finest universities in the world.", "Tôi rất vinh dự được ở đây cùng các bạn hôm nay trong lễ tốt nghiệp của một trong những đại học danh giá nhất thế giới."),
                (27.0, 31.5, "Truth be told, I never graduated from college.", "Nói thật lòng, tôi chưa bao giờ tốt nghiệp đại học."),
                (32.5, 37.0, "And this is the closest I have ever gotten to a college graduation.", "Và đây là lần gần nhất tôi từng chạm tới một lễ tốt nghiệp đại học."),
                (38.0, 44.0, "Today I want to tell you three stories from my life. That is it. No big deal. Just three stories.", "Hôm nay tôi muốn kể cho các bạn ba câu chuyện từ cuộc đời mình. Chỉ vậy thôi. Không có gì to tát. Chỉ ba câu chuyện."),
                (45.5, 50.0, "The first story is about connecting the dots.", "Câu chuyện đầu tiên nói về việc kết nối những dấu chấm."),
                (52.0, 58.0, "I dropped out of Reed College after the first six months, but then stayed around as a drop-in for another 18 months.", "Tôi bỏ học ở trường Reed College sau sáu tháng đầu, nhưng vẫn ở lại học ké thêm 18 tháng nữa."),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (s, e, t, tr))| ListeningSegment {
                index: i,
                start_sec: s,
                end_sec: e,
                text: t.to_string(),
                translation: tr.to_string(),
            })
            .collect(),
        },
        ListeningLesson {
            id: Uuid::new_v4(),
            youtube_id: "qp0HIF3SfI4".to_string(),
            youtube_url: "https://www.youtube.com/watch?v=qp0HIF3SfI4".to_string(),
            title: "How great leaders inspire action — Simon Sinek (TED)".to_string(),
            channel: "TED".to_string(),
            level: "B2".to_string(),
            topic: "Kinh doanh".to_string(),
            is_custom: false,
            completed_indices: Vec::new(),
            created_at: now - Duration::days(1),
            segments: vec![
                (15.0, 22.0, "How do you explain when things do not go as we assume?", "Bạn giải thích thế nào khi mọi việc không diễn ra như chúng ta vẫn nghĩ?"),
                (22.5, 29.5, "Or better, how do you explain when others are able to achieve things that seem to defy all of the assumptions?", "Hay đúng hơn, bạn giải thích sao khi người khác đạt được những điều dường như đi ngược mọi giả định?"),
                (30.0, 36.5, "For example, why is Apple so innovative?", "Ví dụ, tại sao Apple lại sáng tạo đến vậy?"),
                (37.0, 44.0, "Year after year, after year, they are more innovative than all their competition.", "Năm này qua năm khác, họ luôn sáng tạo hơn mọi đối thủ cạnh tranh."),
                (44.5, 50.5, "And yet, they are just a computer company. They are just like everyone else.", "Ấy vậy mà họ cũng chỉ là một công ty máy tính. Họ cũng giống như mọi công ty khác."),
                (51.0, 58.5, "They have the same access to the same talent, the same agencies, the same consultants, the same media.", "Họ có cùng nguồn nhân tài, cùng công ty quảng cáo, cùng chuyên gia tư vấn và cùng truyền thông."),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (s, e, t, tr))| ListeningSegment {
                index: i,
                start_sec: s,
                end_sec: e,
                text: t.to_string(),
                translation: tr.to_string(),
            })
            .collect(),
        },
    ]
}
