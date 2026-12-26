// Hermetic hardening tests for the local calendar-month stats reset window.
use super::*;
use chrono::FixedOffset;

fn at(offset_hours: i32, y: i32, m: u32, d: u32, h: u32, min: u32) -> DateTime<FixedOffset> {
    FixedOffset::east_opt(offset_hours * 3600)
        .unwrap()
        .with_ymd_and_hms(y, m, d, h, min, 0)
        .unwrap()
}

fn stats(last_reset: i64, words: u64) -> AggregatedStats {
    AggregatedStats {
        last_reset_timestamp: last_reset,
        words_this_month: words,
        ..AggregatedStats::default()
    }
}

#[test]
fn first_run_initializes_reset_timestamp() {
    let now = at(1, 2026, 11, 10, 12, 0);
    let mut s = stats(0, 42);
    assert!(maybe_reset_month(&mut s, &now));
    assert_eq!(s.last_reset_timestamp, now.timestamp());
    assert_eq!(s.words_this_month, 0);
}

#[test]
fn out_of_range_timestamp_resets() {
    assert!(should_reset_month(i64::MAX, &at(1, 2026, 11, 10, 12, 0)));
}

#[test]
fn same_month_does_not_reset() {
    let last = at(1, 2026, 10, 1, 0, 30).timestamp();
    assert!(!should_reset_month(last, &at(1, 2026, 10, 31, 23, 59)));
}

#[test]
fn thirty_days_inside_same_month_does_not_reset() {
    let last = at(1, 2026, 10, 1, 8, 0).timestamp();
    let mut s = stats(last, 500);
    assert!(!maybe_reset_month(&mut s, &at(1, 2026, 10, 31, 9, 0)));
    assert_eq!(s.words_this_month, 500);
    assert_eq!(s.last_reset_timestamp, last);
}

#[test]
fn crossing_month_resets_and_keeps_lifetime_totals() {
    let now = at(1, 2026, 11, 1, 0, 0);
    let mut s = AggregatedStats {
        last_reset_timestamp: at(1, 2026, 10, 31, 23, 59).timestamp(),
        words_this_month: 4200,
        wpm_sum: 120.0,
        wpm_count: 2,
        total_audio_bytes: 1024,
    };
    assert!(maybe_reset_month(&mut s, &now));
    assert_eq!(s.words_this_month, 0);
    assert_eq!(s.last_reset_timestamp, now.timestamp());
    assert!(!maybe_reset_month(&mut s, &at(1, 2026, 11, 1, 0, 5)));
    assert_eq!(s.wpm_count, 2);
    assert_eq!(s.total_audio_bytes, 1024);
}

#[test]
fn uses_local_month_not_utc() {
    let last = at(2, 2026, 10, 15, 12, 0).timestamp();
    assert!(should_reset_month(last, &at(2, 2026, 11, 1, 1, 0)));
}

#[test]
fn clock_moved_back_to_prior_month_resets() {
    let last = at(1, 2026, 12, 5, 12, 0).timestamp();
    assert!(should_reset_month(last, &at(1, 2026, 11, 20, 12, 0)));
}

#[test]
fn next_month_start_is_first_day_midnight_local() {
    assert_eq!(
        next_month_start_ts(&at(1, 2026, 11, 10, 12, 0)).unwrap(),
        at(1, 2026, 12, 1, 0, 0).timestamp()
    );
}

#[test]
fn december_rolls_to_january() {
    assert_eq!(
        next_month_start_ts(&at(0, 2026, 12, 15, 0, 0)).unwrap(),
        at(0, 2027, 1, 1, 0, 0).timestamp()
    );
}

#[test]
fn legacy_stats_file_without_wpm_fields_still_loads() {
    let s: AggregatedStats = serde_json::from_str(
        r#"{"words_this_month":3,"last_reset_timestamp":10,"total_audio_bytes":5}"#,
    )
    .unwrap();
    assert_eq!(s.wpm_count, 0);
    assert_eq!(s.wpm_sum, 0.0);
    assert_eq!(s.words_this_month, 3);
    assert!(serde_json::from_str::<AggregatedStats>(r#"{"wpm_sum":1.0}"#).is_err());
}
