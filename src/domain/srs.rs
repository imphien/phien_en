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

/// Applies fixed short-cycle spaced repetition intervals:
/// - Again (Học lại): 1 phút
/// - Hard (Khó): 1 giờ
/// - Good (Tốt): 3 giờ
/// - Easy (Dễ): 12 giờ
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
            next.repetitions = next.repetitions.max(1);
            next.interval_days = 0;
            next.ease_factor = (next.ease_factor - 0.15).max(MIN_EASE_FACTOR);
            next.due_at = now + Duration::hours(1);
            next.status = CardStatus::Learning;
        }
        ReviewRating::Good => {
            next.repetitions = next.repetitions.saturating_add(1);
            next.interval_days = 0;
            next.due_at = now + Duration::hours(3);
            next.status = CardStatus::Review;
        }
        ReviewRating::Easy => {
            next.repetitions = next.repetitions.saturating_add(1);
            next.interval_days = 1;
            next.ease_factor = (next.ease_factor + 0.15).min(3.0);
            next.due_at = now + Duration::hours(12);
            next.status = CardStatus::Review;
        }
    }

    next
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
    fn ratings_schedule_expected_short_intervals() {
        let now = sample_now();
        let state = SrsState::new_card(now);

        let again = apply_review(&state, ReviewRating::Again, now);
        assert_eq!(again.due_at, now + Duration::minutes(1));
        assert_eq!(again.status, CardStatus::Learning);

        let hard = apply_review(&state, ReviewRating::Hard, now);
        assert_eq!(hard.due_at, now + Duration::hours(1));
        assert_eq!(hard.status, CardStatus::Learning);

        let good = apply_review(&state, ReviewRating::Good, now);
        assert_eq!(good.due_at, now + Duration::hours(3));
        assert_eq!(good.status, CardStatus::Review);

        let easy = apply_review(&state, ReviewRating::Easy, now);
        assert_eq!(easy.due_at, now + Duration::hours(12));
        assert_eq!(easy.status, CardStatus::Review);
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
    fn preview_intervals_formats_clean_labels() {
        let now = sample_now();
        let state = SrsState::new_card(now);
        let preview = preview_intervals(&state, now);

        assert_eq!(preview.again, "1 phút");
        assert_eq!(preview.hard, "1 giờ");
        assert_eq!(preview.good, "3 giờ");
        assert_eq!(preview.easy, "12 giờ");
    }
}
