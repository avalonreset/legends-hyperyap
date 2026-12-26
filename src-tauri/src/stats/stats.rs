use anyhow::{Context, Result};
use chrono::{DateTime, Datelike, Local, NaiveDate, TimeZone};

use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Emitter};

use super::types::{AggregatedStats, UsageStats};

fn should_reset_month<Tz: TimeZone>(last_reset_ts: i64, now: &DateTime<Tz>) -> bool {
    match DateTime::from_timestamp(last_reset_ts, 0) {
        Some(last_reset) if last_reset_ts != 0 => {
            let last_reset = last_reset.with_timezone(&now.timezone());
            (last_reset.year(), last_reset.month()) != (now.year(), now.month())
        }
        _ => true,
    }
}

fn maybe_reset_month<Tz: TimeZone>(stats: &mut AggregatedStats, now: &DateTime<Tz>) -> bool {
    if should_reset_month(stats.last_reset_timestamp, now) {
        stats.words_this_month = 0;
        stats.last_reset_timestamp = now.timestamp();
        return true;
    }
    false
}

fn next_month_start_ts<Tz: TimeZone>(now: &DateTime<Tz>) -> Result<i64> {
    let (year, month) = match now.month() {
        12 => (now.year() + 1, 1),
        month => (now.year(), month + 1),
    };
    let date = NaiveDate::from_ymd_opt(year, month, 1).context("Invalid next month start date")?;
    let midnight = date.and_hms_opt(0, 0, 0).context("Invalid midnight")?;
    let timezone = now.timezone();
    let next_reset = timezone
        .from_local_datetime(&midnight)
        .earliest()
        .or_else(|| {
            date.and_hms_opt(1, 0, 0)
                .and_then(|fallback| timezone.from_local_datetime(&fallback).earliest())
        })
        .context("Next month start is unavailable in the local timezone")?;
    Ok(next_reset.timestamp())
}

fn stats_file_path(app: &AppHandle) -> Result<PathBuf> {
    let dir = tauri::Manager::path(app).app_data_dir()?;
    if !dir.exists() {
        fs::create_dir_all(&dir)?;
    }
    Ok(dir.join("stats_aggregated.json"))
}

fn read_stats(app: &AppHandle) -> Result<AggregatedStats> {
    let path = stats_file_path(app)?;
    if !path.exists() {
        return Ok(AggregatedStats::default());
    }
    let content = fs::read_to_string(path)?;
    let data = serde_json::from_str::<AggregatedStats>(&content)?;
    Ok(data)
}

fn write_stats(app: &AppHandle, data: &AggregatedStats) -> Result<()> {
    let path = stats_file_path(app)?;
    let content = serde_json::to_string_pretty(data)?;
    fs::write(path, content)?;
    Ok(())
}

pub fn add_transcription_session(
    app: &AppHandle,
    word_count: u64,
    duration_seconds: f64,
    wav_size_bytes: u64,
) -> Result<()> {
    let mut stats = read_stats(app)?;

    if word_count > 0 && duration_seconds > 0.0 {
        let minutes = duration_seconds / 60.0;
        if minutes > 0.0 {
            let wpm = (word_count as f64) / minutes;
            stats.wpm_sum += wpm;
            stats.wpm_count += 1;
        }
    }

    let now = Local::now();
    maybe_reset_month(&mut stats, &now);
    stats.words_this_month += word_count;

    stats.total_audio_bytes += wav_size_bytes;

    write_stats(app, &stats)?;

    app.emit("stats_updated", ())?;
    Ok(())
}

pub fn compute_stats(app: &AppHandle) -> Result<UsageStats> {
    let mut stats = read_stats(app)?;
    let now = Local::now();
    if maybe_reset_month(&mut stats, &now) {
        write_stats(app, &stats)?;
    }

    let writing_speed_wpm = if stats.wpm_count > 0 {
        stats.wpm_sum / (stats.wpm_count as f64)
    } else {
        0.0
    };

    let words_current_month = stats.words_this_month;

    let local_audio_mb = (stats.total_audio_bytes as f64) / 1_000_000.0;

    Ok(UsageStats {
        writing_speed_wpm,
        words_current_month,
        local_audio_mb,
        next_reset_timestamp: next_month_start_ts(&now)?,
    })
}

#[cfg(test)]
#[path = "stats_hardening_tests.rs"]
mod hardening_tests;
