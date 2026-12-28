use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::{DbOp, DbWriter};
use crate::error::AppError;
use crate::reading::{ReadingExplanation, ReadingPassage};

#[derive(Debug, Default, Serialize, Deserialize)]
struct ReadingStoreData {
    version: u32,
    passages: Vec<ReadingPassage>,
}

#[derive(Debug, Clone)]
pub struct ReadingStore {
    passages: Arc<RwLock<Vec<ReadingPassage>>>,
    path: Option<PathBuf>,
    db: Option<DbWriter>,
}

impl ReadingStore {
    pub fn in_memory() -> Self {
        Self {
            passages: Arc::new(RwLock::new(Vec::new())),
            path: None,
            db: None,
        }
    }

    pub fn from_db(loaded: Vec<ReadingPassage>, writer: DbWriter) -> Self {
        Self {
            passages: Arc::new(RwLock::new(loaded)),
            path: None,
            db: Some(writer),
        }
    }

    pub fn open_or_create(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let passages = if path.exists() {
            fs::read_to_string(&path)
                .ok()
                .and_then(|raw| serde_json::from_str::<ReadingStoreData>(&raw).ok())
                .map(|d| d.passages)
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        let store = Self {
            passages: Arc::new(RwLock::new(passages)),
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
            let guard = self.passages.read().expect("reading passages RwLock poisoned");
            ReadingStoreData {
                version: 2,
                passages: guard.clone(),
            }
        };
        if let Err(err) = write_json_atomic(path, &snapshot) {
            tracing::error!("Không thể lưu bài luyện đọc ra {}: {err}", path.display());
        }
    }

    pub fn list_passages(&self, query: &str, level: &str) -> Vec<ReadingPassage> {
        let guard = self.passages.read().expect("reading passages RwLock poisoned");
        let q = query.trim().to_lowercase();
        let lv = level.trim().to_uppercase();

        let mut list: Vec<ReadingPassage> = guard
            .iter()
            .filter(|p| {
                let match_q = q.is_empty()
                    || p.title.to_lowercase().contains(&q)
                    || p.topic.to_lowercase().contains(&q)
                    || p.source_name.to_lowercase().contains(&q);
                let match_lv = lv.is_empty() || lv == "ALL" || p.level.eq_ignore_ascii_case(&lv);
                match_q && match_lv
            })
            .cloned()
            .collect();

        list.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        list
    }

    pub fn get_passage(&self, id: Uuid) -> Result<ReadingPassage, AppError> {
        let guard = self.passages.read().expect("reading passages RwLock poisoned");
        guard
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy bài đọc {id}")))
    }

    pub fn add_passage(&self, passage: ReadingPassage) -> ReadingPassage {
        {
            let mut guard = self.passages.write().expect("reading passages RwLock poisoned");
            guard.insert(0, passage.clone());
        }
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::InsertReadingPassage {
                user_id: db.user_id(),
                passage: passage.clone(),
            });
        }
        self.persist();
        passage
    }

    pub fn delete_passage(&self, id: Uuid) -> Result<(), AppError> {
        {
            let mut guard = self.passages.write().expect("reading passages RwLock poisoned");
            let before = guard.len();
            guard.retain(|p| p.id != id);
            if guard.len() == before {
                return Err(AppError::NotFound(format!("Không tìm thấy bài đọc {id}")));
            }
        }
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::DeleteReadingPassage {
                user_id: db.user_id(),
                passage_id: id,
            });
        }
        self.persist();
        Ok(())
    }

    pub fn save_submission(
        &self,
        id: Uuid,
        user_answers: HashMap<String, String>,
        score: usize,
    ) -> Result<(), AppError> {
        {
            let mut guard = self.passages.write().expect("reading passages RwLock poisoned");
            let p = guard
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy bài đọc {id}")))?;
            p.user_answers = user_answers.clone();
            p.submitted = true;
            p.last_score = Some(score);
        }
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::SaveReadingSubmission {
                user_id: db.user_id(),
                passage_id: id,
                user_answers,
                score,
            });
        }
        self.persist();
        Ok(())
    }

    pub fn reset_attempt(&self, id: Uuid) -> Result<(), AppError> {
        {
            let mut guard = self.passages.write().expect("reading passages RwLock poisoned");
            let p = guard
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy bài đọc {id}")))?;
            p.user_answers.clear();
            p.submitted = false;
            p.last_score = None;
        }
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::ResetReadingAttempt {
                user_id: db.user_id(),
                passage_id: id,
            });
        }
        self.persist();
        Ok(())
    }

    pub fn save_explanation(
        &self,
        id: Uuid,
        question_number: usize,
        explanation: ReadingExplanation,
    ) -> Result<String, AppError> {
        let verified = {
            let mut guard = self.passages.write().expect("reading passages RwLock poisoned");
            let p = guard
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy bài đọc {id}")))?;

            let mut target_ans = String::new();
            let mut found = false;
            for g in &mut p.groups {
                for q in &mut g.questions {
                    if q.number == question_number {
                        if q.answer.trim().is_empty() && !explanation.answer_verified.trim().is_empty() {
                            q.answer = explanation.answer_verified.trim().to_string();
                        }
                        target_ans = q.answer.clone();
                        q.explanation = Some(explanation.clone());
                        found = true;
                        break;
                    }
                }
                if found {
                    break;
                }
            }
            if !found {
                return Err(AppError::NotFound(format!(
                    "Không tìm thấy câu hỏi số {question_number}"
                )));
            }
            target_ans
        };
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::SaveReadingExplanation {
                passage_id: id,
                question_number,
                verified_answer: verified.clone(),
                explanation,
            });
        }
        self.persist();
        Ok(verified)
    }

    pub fn save_translations(&self, id: Uuid, translations: Vec<String>) -> Result<(), AppError> {
        {
            let mut guard = self.passages.write().expect("reading passages RwLock poisoned");
            let p = guard
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or_else(|| AppError::NotFound(format!("Không tìm thấy bài đọc {id}")))?;
            p.paragraph_translations = translations.clone();
        }
        if let Some(db) = self.db.as_ref() {
            db.send(DbOp::SaveReadingTranslations {
                passage_id: id,
                translations,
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
