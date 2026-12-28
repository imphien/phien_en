use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::{DbOp, DbWriter};
use crate::error::AppError;
use crate::writing::{WritingEvaluation, WritingItem, WritingLesson};

#[derive(Debug, Default, Serialize, Deserialize)]
struct WritingStoreData {
    version: u32,
    lessons: Vec<WritingLesson>,
}

#[derive(Debug, Clone)]
pub struct WritingStore {
    lessons: Arc<RwLock<Vec<WritingLesson>>>,
    path: Option<PathBuf>,
    db: Option<DbWriter>,
}

impl WritingStore {
    pub fn in_memory() -> Self {
        Self {
            lessons: Arc::new(RwLock::new(build_starter_lessons())),
            path: None,
            db: None,
        }
    }

    pub fn from_db(loaded: Vec<WritingLesson>, writer: DbWriter) -> Self {
        let lessons = if loaded.is_empty() {
            let starters = build_starter_lessons();
            for l in &starters {
                writer.send(DbOp::UpsertWritingLesson {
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
            path: None,
            db: Some(writer),
        }
    }

    pub fn open_or_seed(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let lessons = if path.exists() {
            fs::read_to_string(&path)
                .ok()
                .and_then(|raw| serde_json::from_str::<WritingStoreData>(&raw).ok())
                .map(|d| d.lessons)
                .filter(|v| !v.is_empty())
                .unwrap_or_else(build_starter_lessons)
        } else {
            build_starter_lessons()
        };

        let store = Self {
            lessons: Arc::new(RwLock::new(lessons)),
            path: Some(path),
            db: None,
        };
        store.persist();
        store
    }

    fn persist(&self) {
        let Some(path) = self.path.as_ref() else {
            return;
        };
        let snapshot = {
            let guard = self.lessons.read().expect("writing lessons RwLock poisoned");
            WritingStoreData {
                version: 1,
                lessons: guard.clone(),
            }
        };
        if let Err(err) = write_json_atomic(path, &snapshot) {
            tracing::error!("Không thể lưu bài luyện viết ra {}: {err}", path.display());
        }
    }

    pub fn list_lessons(&self) -> Vec<WritingLesson> {
        let guard = self.lessons.read().expect("writing lessons RwLock poisoned");
        let mut list = guard.clone();
        list.sort_by(|a, b| {
            b.is_custom
                .cmp(&a.is_custom)
                .then_with(|| b.created_at.cmp(&a.created_at))
        });
        list
    }

    pub fn get_lesson(&self, id: Uuid) -> Result<WritingLesson, AppError> {
        let guard = self.lessons.read().expect("writing lessons RwLock poisoned");
        guard
            .iter()
            .find(|l| l.id == id)
            .cloned()
            .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy bài luyện viết {id}")))
    }

    pub fn add_lesson(&self, lesson: WritingLesson) -> WritingLesson {
        {
            let mut guard = self.lessons.write().expect("writing lessons RwLock poisoned");
            guard.insert(0, lesson.clone());
        }
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::UpsertWritingLesson {
                user_id: db.user_id(),
                lesson: lesson.clone(),
            });
        }
        self.persist();
        lesson
    }

    pub fn save_item_evaluation(
        &self,
        lesson_id: Uuid,
        item_index: usize,
        user_answer: String,
        evaluation: WritingEvaluation,
    ) -> Result<(), AppError> {
        {
            let mut guard = self.lessons.write().expect("writing lessons RwLock poisoned");
            let lesson = guard
                .iter_mut()
                .find(|l| l.id == lesson_id)
                .ok_or_else(|| {
                    AppError::NotFound(format!("Không tìm thấy bài luyện viết {lesson_id}"))
                })?;
            let item = lesson.items.get_mut(item_index).ok_or_else(|| {
                AppError::NotFound(format!("Không tìm thấy câu số {}", item_index + 1))
            })?;
            item.user_answer = user_answer.clone();
            item.last_evaluation = Some(evaluation.clone());
        }
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::UpdateWritingItemEval {
                lesson_id,
                item_index,
                user_answer,
                evaluation,
            });
        }
        self.persist();
        Ok(())
    }

    pub fn replace_lesson_items(
        &self,
        lesson_id: Uuid,
        style: String,
        items: Vec<WritingItem>,
    ) -> Result<WritingLesson, AppError> {
        let updated = {
            let mut guard = self.lessons.write().expect("writing lessons RwLock poisoned");
            let lesson = guard
                .iter_mut()
                .find(|l| l.id == lesson_id)
                .ok_or_else(|| {
                    AppError::NotFound(format!("Không tìm thấy bài luyện viết {lesson_id}"))
                })?;
            lesson.style = style.clone();
            lesson.items = items.clone();
            lesson.clone()
        };
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::ReplaceWritingItems {
                lesson_id,
                style,
                items,
            });
        }
        self.persist();
        Ok(updated)
    }

    pub fn delete_lesson(&self, id: Uuid) -> Result<(), AppError> {
        {
            let mut guard = self.lessons.write().expect("writing lessons RwLock poisoned");
            let before = guard.len();
            guard.retain(|l| l.id != id);
            if guard.len() == before {
                return Err(AppError::NotFound(format!(
                    "Không tìm thấy bài luyện viết {id}"
                )));
            }
        }
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::DeleteWritingLesson {
                user_id: db.user_id(),
                lesson_id: id,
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

fn build_starter_lessons() -> Vec<WritingLesson> {
    let now = Utc::now();

    // Starter 1: Coherent Travel Dialogue (beginning -> middle -> end)
    let travel_dialogue = vec![
        ("Lan", "Bạn đã bao giờ đi Nhật Bản chưa?", "Have you ever been to Japan?", ["Dùng thì hiện tại hoàn thành: Have you ever + V3...?", "Từ khóa: ever (từng), been to (từng đến)", "Bắt đầu bằng: Have you ever..."]),
        ("Minh", "Rồi, mùa thu năm ngoái tôi đã đến Kyoto một tuần.", "Yes, I went to Kyoto for a week last autumn.", ["Dùng thì quá khứ đơn: went (quá khứ của go).", "Từ khóa: last autumn (mùa thu năm ngoái), for a week", "Bắt đầu bằng: Yes, I went..."]),
        ("Lan", "Tuyệt quá! Bạn ở khách sạn nào khi tới đó?", "That sounds amazing! Which hotel did you stay at there?", ["Dùng câu hỏi quá khứ đơn: Which hotel did you + V...?", "Từ khóa: sound amazing (nghe thật tuyệt), stay at (ở tại)", "Bắt đầu bằng: That sounds amazing..."]),
        ("Minh", "Tôi đặt một khách sạn nhỏ rất gần ga tàu và có bữa sáng miễn phí.", "I booked a small hotel very close to the train station with free breakfast.", ["Dùng quá khứ đơn 'booked' và cụm 'close to'.", "Từ khóa: book (đặt phòng), train station, free breakfast", "Bắt đầu bằng: I booked a..."]),
        ("Lan", "Đi lại ở đó có dễ không? Tôi nghe nói tàu điện rất đúng giờ.", "Was it easy to get around there? I heard the trains are very punctual.", ["Dùng cấu trúc: Was it easy to + V...?", "Từ khóa: get around (đi lại quanh đó), punctual (đúng giờ)", "Bắt đầu bằng: Was it easy..."]),
        ("Minh", "Rất dễ luôn, chỉ cần mua thẻ tàu ở sân bay là đi được khắp nơi.", "It was super easy; you just buy a transit card at the airport to travel everywhere.", ["Dùng quá khứ đơn mô tả trải nghiệm + 'to + V' chỉ mục đích.", "Từ khóa: transit card (thẻ tàu xe), airport, everywhere", "Bắt đầu bằng: It was super..."]),
        ("Lan", "Còn đồ ăn thì sao? Món nào khiến bạn nhớ nhất?", "What about the food? Which dish was the most memorable for you?", ["Dùng cấu trúc hỏi nối tiếp: What about...?", "Từ khóa: dish (món ăn), memorable (đáng nhớ)", "Bắt đầu bằng: What about the..."]),
        ("Minh", "Tôi mê nhất là ramen nóng vào buổi tối trời se lạnh.", "I loved hot ramen the most on chilly evenings.", ["Dùng thì quá khứ đơn + 'the most' để nhấn mạnh.", "Từ khóa: chilly (se lạnh), evenings", "Bắt đầu bằng: I loved hot..."]),
        ("Lan", "Nghe thích quá, mùa xuân tới tôi nhất định sẽ lên kế hoạch đi thử.", "That sounds wonderful; I will definitely plan a trip there next spring.", ["Dùng thì tương lai đơn 'will definitely + V'.", "Từ khóa: definitely (nhất định), plan a trip, next spring", "Bắt đầu bằng: That sounds wonderful..."]),
        ("Minh", "Khi nào cần lịch trình chi tiết thì cứ nhắn tôi gửi cho nhé!", "Whenever you need a detailed itinerary, just text me and I will send it to you!", ["Dùng liên từ 'Whenever' + câu mệnh lệnh thân thiện.", "Từ khóa: detailed itinerary (lịch trình chi tiết), text me", "Bắt đầu bằng: Whenever you need..."]),
    ];

    // Starter 2: Coherent Daily Routine Paragraph (morning -> work -> evening -> reflection)
    let daily_paragraph = vec![
        ("", "Mỗi sáng tôi thường thức dậy lúc sáu giờ rưỡi để bắt đầu ngày mới thật thong thả.", "Every morning, I usually wake up at six thirty to start my day calmly.", ["Dùng hiện tại đơn + 'to + V' chỉ mục đích.", "Từ khóa: wake up (thức dậy), calmly (thong thả)", "Bắt đầu bằng: Every morning, I..."]),
        ("", "Đầu tiên, tôi uống một ly nước ấm rồi giãn cơ khoảng mười phút.", "First, I drink a glass of warm water and stretch for about ten minutes.", ["Dùng từ nối trình tự 'First' + hiện tại đơn.", "Từ khóa: warm water, stretch (giãn cơ)", "Bắt đầu bằng: First, I drink..."]),
        ("", "Sau đó, tôi chuẩn bị một bữa sáng đơn giản với trứng và cà phê đen.", "After that, I prepare a simple breakfast with eggs and black coffee.", ["Dùng từ nối 'After that' nối tiếp câu trước.", "Từ khóa: prepare (chuẩn bị), black coffee", "Bắt đầu bằng: After that, I..."]),
        ("", "Đúng tám giờ, tôi ra khỏi nhà và đi bộ khoảng mười lăm phút đến văn phòng.", "At eight sharp, I leave home and walk about fifteen minutes to the office.", ["Dùng 'at eight sharp' (đúng 8 giờ) + hiện tại đơn.", "Từ khóa: leave home (ra khỏi nhà), walk to the office", "Bắt đầu bằng: At eight sharp..."]),
        ("", "Buổi sáng là lúc tôi tập trung nhất nên tôi luôn làm các việc quan trọng trước.", "Morning is when I am most focused, so I always handle important tasks first.", ["Dùng 'so' để nối nguyên nhân – kết quả.", "Từ khóa: focused (tập trung), handle important tasks", "Bắt đầu bằng: Morning is when..."]),
        ("", "Đến trưa, tôi thường ăn cơm cùng đồng nghiệp và trò chuyện nhẹ nhàng để xả hơi.", "At noon, I usually have lunch with my colleagues and chat lightly to unwind.", ["Dùng hiện tại đơn + 'to unwind' (để thư giãn).", "Từ khóa: colleagues (đồng nghiệp), unwind (xả hơi)", "Bắt đầu bằng: At noon, I..."]),
        ("", "Sau giờ làm, tôi dành ba mươi phút chạy bộ trong công viên gần nhà.", "After work, I spend thirty minutes jogging in the park near my house.", ["Dùng cấu trúc: spend + thời gian + V-ing.", "Từ khóa: jogging (chạy bộ), near my house", "Bắt đầu bằng: After work, I..."]),
        ("", "Buổi tối tôi nấu bữa cơm đơn giản rồi đọc sách hoặc học thêm tiếng Anh.", "In the evening, I cook a simple dinner and then read a book or study English.", ["Dùng cụm 'In the evening' + 'and then'.", "Từ khóa: cook dinner, study English", "Bắt đầu bằng: In the evening..."]),
        ("", "Trước khi ngủ, tôi cố gắng không dùng điện thoại để ngủ ngon hơn.", "Before bed, I try not to use my phone so I can sleep better.", ["Dùng cấu trúc: try not to + V.", "Từ khóa: before bed, sleep better (ngủ ngon hơn)", "Bắt đầu bằng: Before bed, I..."]),
        ("", "Nhờ duy trì nhịp sinh hoạt đều đặn này, tôi luôn thấy nhiều năng lượng mỗi ngày.", "By keeping this steady routine, I always feel energized every single day.", ["Dùng 'By + V-ing' để kết đoạn tổng kết.", "Từ khóa: steady routine (nhịp sinh hoạt đều đặn), energized (tràn năng lượng)", "Bắt đầu bằng: By keeping this..."]),
    ];

    // Starter 3: Coherent Work Meeting Dialogue
    let work_dialogue = vec![
        ("Quản lý", "Chào bạn, tiến độ báo cáo quý này của nhóm mình tới đâu rồi?", "Hi, how is our team's progress on this quarter's report going?", ["Dùng câu hỏi hiện tại tiếp diễn: How is ... going?", "Từ khóa: progress (tiến độ), quarter's report", "Bắt đầu bằng: Hi, how is..."]),
        ("Nhân viên", "Chúng tôi đã hoàn thành khoảng tám mươi phần trăm và đang rà soát lại số liệu.", "We have completed about eighty percent and are double-checking the figures.", ["Dùng hiện tại hoàn thành (have completed) + hiện tại tiếp diễn.", "Từ khóa: double-check (rà soát kỹ), figures (số liệu)", "Bắt đầu bằng: We have completed..."]),
        ("Quản lý", "Tốt quá. Có phần nào đang gặp khó khăn hoặc bị chậm tiến độ không?", "Great. Is there any part running into difficulties or falling behind schedule?", ["Dùng 'Is there any...' + cụm V-ing.", "Từ khóa: run into difficulties, behind schedule (chậm tiến độ)", "Bắt đầu bằng: Great. Is there..."]),
        ("Nhân viên", "Phần thiết kế biểu đồ hơi phức tạp nên tôi cần thêm thời gian đến sáng mai.", "The chart design section is a bit complex, so I need until tomorrow morning.", ["Dùng 'so' nối nguyên nhân – đề xuất.", "Từ khóa: chart design, complex (phức tạp)", "Bắt đầu bằng: The chart design..."]),
        ("Quản lý", "Được thôi, vậy chúng ta dời buổi duyệt cuối sang hai giờ chiều mai nhé.", "No problem, let's reschedule the final review to two p.m. tomorrow then.", ["Dùng 'Let's + V' để thống nhất lịch.", "Từ khóa: reschedule (dời lịch), final review (buổi duyệt cuối)", "Bắt đầu bằng: No problem, let's..."]),
        ("Nhân viên", "Cảm ơn anh, tôi sẽ gửi bản nháp trước giờ trưa để anh xem qua.", "Thank you, I will send the draft before noon so you can take a look.", ["Dùng tương lai đơn 'will send' + 'so you can...'.", "Từ khóa: draft (bản nháp), take a look (xem qua)", "Bắt đầu bằng: Thank you, I..."]),
        ("Quản lý", "Rất rõ ràng. Nếu cần thêm hỗ trợ từ nhóm dữ liệu thì cứ báo tôi ngay nhé.", "Very clear. If you need extra support from the data team, let me know right away.", ["Dùng câu điều kiện loại 1: If you need..., let me know...", "Từ khóa: extra support (hỗ trợ thêm), right away (ngay lập tức)", "Bắt đầu bằng: Very clear. If..."]),
        ("Nhân viên", "Vâng, cảm ơn anh nhiều, tôi sẽ cập nhật ngay khi có kết quả mới.", "Sure, thank you very much; I will update you as soon as there are new results.", ["Dùng 'as soon as' (ngay khi) + hiện tại đơn.", "Từ khóa: update someone, new results", "Bắt đầu bằng: Sure, thank you..."]),
    ];

    vec![
        make_lesson("Du lịch Nhật Bản", "A2", "dialogue", travel_dialogue, now - Duration::days(3)),
        make_lesson("Một ngày của tôi", "A1", "paragraph", daily_paragraph, now - Duration::days(2)),
        make_lesson("Trao đổi tiến độ công việc", "B1", "dialogue", work_dialogue, now - Duration::days(1)),
    ]
}

fn make_lesson(
    topic: &str,
    level: &str,
    style: &str,
    rows: Vec<(&str, &str, &str, [&str; 3])>,
    created_at: chrono::DateTime<Utc>,
) -> WritingLesson {
    WritingLesson {
        id: Uuid::new_v4(),
        topic: topic.to_string(),
        level: level.to_string(),
        style: style.to_string(),
        is_custom: false,
        items: rows
            .into_iter()
            .enumerate()
            .map(|(i, (speaker, vi, en, hints))| WritingItem {
                index: i,
                speaker: speaker.to_string(),
                vi: vi.to_string(),
                sample_en: en.to_string(),
                hints: hints.into_iter().map(ToString::to_string).collect(),
                user_answer: String::new(),
                last_evaluation: None,
            })
            .collect(),
        created_at,
    }
}
