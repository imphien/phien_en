use chrono::{DateTime, Duration, Utc};

use crate::domain::models::{CardStatus, ReviewRating, SrsState};

pub const MIN_EASE_FACTOR: f64 = 1.3;
pub const MASTERED_INTERVAL_DAYS: u32 = 21;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntervalPreview {
    pub again: String,
    pub hard: String,
    pub good: String,
    pub easy: String,
}

/// Applies an enhanced SM-2 spaced repetition review calculation.
/// Pure function so it is deterministic and trivially testable.
pub fn apply_review(state: &SrsState, rating: ReviewRating, now: DateTime<Utc>) -> SrsState {
    let mut next = state.clone();

    match rating {
        ReviewRating::Again => {
            next.repetitions = 0;
            next.interval_days = 0;
            next.lapses = next.lapses.saturating_add(1);
            next.ease_factor = (next.ease_factor - 0.20).max(MIN_EASE_FACTOR);
            next.due_at = now + Duration::minutes(1);
            next.status = CardStatus::Learning;
        }
        ReviewRating::Hard => {
            next.ease_factor = (next.ease_factor - 0.15).max(MIN_EASE_FACTOR);
            if next.repetitions == 0 {
                next.repetitions = 1;
                next.interval_days = 1;
                next.due_at = now + Duration::hours(12);
                next.status = CardStatus::Learning;
            } else {
                let scaled = ((next.interval_days.max(1) as f64) * 1.2).round() as u32;
                next.interval_days = scaled.max(next.interval_days.max(1));
                next.due_at = now + Duration::days(next.interval_days as i64);
                next.status = status_for_interval(next.interval_days);
            }
        }
        ReviewRating::Good => {
            next.repetitions = next.repetitions.saturating_add(1);
            next.interval_days = match next.repetitions {
                1 => 1,
                2 => 6,
                _ => ((next.interval_days.max(1) as f64) * next.ease_factor).round() as u32,
            }
            .max(1);
            next.due_at = now + Duration::days(next.interval_days as i64);
            next.status = status_for_interval(next.interval_days);
        }
        ReviewRating::Easy => {
            next.repetitions = next.repetitions.saturating_add(1);
            next.ease_factor = (next.ease_factor + 0.15).min(3.0);
            let base = match next.repetitions {
                1 => 4,
                2 => 8,
                _ => ((next.interval_days.max(1) as f64) * next.ease_factor * 1.3).round() as u32,
            };
            next.interval_days = base.max(4);
            next.due_at = now + Duration::days(next.interval_days as i64);
            next.status = status_for_interval(next.interval_days);
        }
    }

    next
}

fn status_for_interval(interval_days: u32) -> CardStatus {
    if interval_days >= MASTERED_INTERVAL_DAYS {
        CardStatus::Mastered
    } else {
        CardStatus::Review
    }
}

/// Computes human-readable interval labels for each rating button (Anki-style).
pub fn preview_intervals(state: &SrsState, now: DateTime<Utc>) -> IntervalPreview {
    IntervalPreview {
        again: format_duration_preview(&apply_review(state, ReviewRating::Again, now), now),
        hard: format_duration_preview(&apply_review(state, ReviewRating::Hard, now), now),
        good: format_duration_preview(&apply_review(state, ReviewRating::Good, now), now),
        easy: format_duration_preview(&apply_review(state, ReviewRating::Easy, now), now),
    }
}

fn format_duration_preview(next: &SrsState, now: DateTime<Utc>) -> String {
    let secs = next.due_at.signed_duration_since(now).num_seconds();
    if secs <= 90 {
        return "1 phút".to_string();
    }
    let hours = secs / 3600;
    if hours < 24 {
        return format!("{hours} giờ");
    }
    let days = (secs + 43_200) / 86_400;
    if days >= 30 {
        let months = (days as f64) / 30.0;
        if (months - months.round()).abs() < 0.15 {
            return format!("{} tháng", months.round() as i64);
        }
        return format!("{months:.1} tháng");
    }
    format!("{days} ngày")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn sample_now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 24, 8, 0, 0).unwrap()
    }

    #[test]
    fn good_progression_follows_sm2_schedule() {
        let now = sample_now();
        let state = SrsState::new_card(now);

        let after_1 = apply_review(&state, ReviewRating::Good, now);
        assert_eq!(after_1.repetitions, 1);
        assert_eq!(after_1.interval_days, 1);
        assert_eq!(after_1.status, CardStatus::Review);

        let after_2 = apply_review(&after_1, ReviewRating::Good, now);
        assert_eq!(after_2.repetitions, 2);
        assert_eq!(after_2.interval_days, 6);
        assert_eq!(after_2.status, CardStatus::Review);

        let after_3 = apply_review(&after_2, ReviewRating::Good, now);
        assert_eq!(after_3.repetitions, 3);
        assert_eq!(after_3.interval_days, 15);
        assert_eq!(after_3.status, CardStatus::Review);

        let after_4 = apply_review(&after_3, ReviewRating::Good, now);
        assert_eq!(after_4.repetitions, 4);
        assert!(after_4.interval_days >= MASTERED_INTERVAL_DAYS);
        assert_eq!(after_4.status, CardStatus::Mastered);
    }

    #[test]
    fn again_resets_progress_and_clamps_ease_factor() {
        let now = sample_now();
        let mut state = SrsState::new_card(now);
        state.repetitions = 5;
        state.interval_days = 30;
        state.ease_factor = 1.35;
        state.status = CardStatus::Mastered;

        let after_lapse = apply_review(&state, ReviewRating::Again, now);
        assert_eq!(after_lapse.repetitions, 0);
        assert_eq!(after_lapse.interval_days, 0);
        assert_eq!(after_lapse.lapses, 1);
        assert!((after_lapse.ease_factor - MIN_EASE_FACTOR).abs() < f64::EPSILON);
        assert_eq!(after_lapse.status, CardStatus::Learning);
        assert_eq!(after_lapse.due_at, now + Duration::minutes(1));
    }

    #[test]
    fn easy_grants_bonus_interval_and_raises_ease() {
        let now = sample_now();
        let state = SrsState::new_card(now);

        let after_easy = apply_review(&state, ReviewRating::Easy, now);
        assert_eq!(after_easy.interval_days, 4);
        assert!(after_easy.ease_factor > 2.5);
        assert_eq!(after_easy.status, CardStatus::Review);
    }

    #[test]
    fn preview_intervals_formats_clean_labels() {
        let now = sample_now();
        let state = SrsState::new_card(now);
        let preview = preview_intervals(&state, now);

        assert_eq!(preview.again, "1 phút");
        assert_eq!(preview.hard, "12 giờ");
        assert_eq!(preview.good, "1 ngày");
        assert_eq!(preview.easy, "4 ngày");
    }
}
