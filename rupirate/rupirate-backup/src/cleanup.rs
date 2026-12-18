//! Cleanup strategies: decide which old backups `backup:clean` deletes.
//!
//! Mirrors Spatie's `DefaultStrategy`: keep all backups for a few days,
//! then thin out to one daily, one weekly, one monthly, one yearly
//! backup, then delete the oldest backups until total storage is under
//! a cap. The newest backup is never deleted, whatever the settings.

use std::collections::HashSet;
use std::path::PathBuf;

use chrono::{DateTime, Datelike, TimeZone, Timelike, Utc};

use crate::backup::BackupFile;

/// A cleanup strategy decides which backups to delete. It receives the
/// backups newest first and returns the paths to delete. Implement this
/// trait and pass it to [`crate::backup::Backup::clean_with`] to replace
/// the default strategy.
pub trait CleanupStrategy: Send + Sync {
    fn backups_to_delete(&self, backups: &[BackupFile]) -> Vec<PathBuf>;
}

/// Spatie's default retention strategy, with its upstream defaults:
///
/// * keep all backups for 7 days
/// * then one backup per day for 16 days
/// * then one backup per week for 8 weeks
/// * then one backup per month for 4 months
/// * then one backup per year for 2 years
/// * then delete the oldest backups until total storage is under
///   5000 MB (`0` disables the cap)
///
/// The newest backup is never deleted.
#[derive(Debug, Clone)]
pub struct DefaultStrategy {
    pub keep_all_days: u32,
    pub keep_daily_days: u32,
    pub keep_weekly_weeks: u32,
    pub keep_monthly_months: u32,
    pub keep_yearly_years: u32,
    pub max_storage_mb: u64,
}

impl Default for DefaultStrategy {
    fn default() -> Self {
        Self {
            keep_all_days: 7,
            keep_daily_days: 16,
            keep_weekly_weeks: 8,
            keep_monthly_months: 4,
            keep_yearly_years: 2,
            max_storage_mb: 5000,
        }
    }
}

impl DefaultStrategy {
    /// A period boundary: a backup created after this instant belongs to
    /// an earlier (shorter-retention) period than one created before it.
    fn boundaries(&self, now: DateTime<Utc>) -> Boundaries {
        let keep_all_until = sub_days(now, u64::from(self.keep_all_days));
        let daily_until = sub_days(keep_all_until, u64::from(self.keep_daily_days));
        let weekly_until = sub_days(daily_until, u64::from(self.keep_weekly_weeks) * 7);
        let monthly_until = sub_months(weekly_until, u64::from(self.keep_monthly_months));
        let yearly_until = sub_months(monthly_until, u64::from(self.keep_yearly_years) * 12);
        Boundaries {
            keep_all_until,
            daily_until,
            weekly_until,
            monthly_until,
            yearly_until,
        }
    }
}

struct Boundaries {
    keep_all_until: DateTime<Utc>,
    daily_until: DateTime<Utc>,
    weekly_until: DateTime<Utc>,
    monthly_until: DateTime<Utc>,
    yearly_until: DateTime<Utc>,
}

/// Subtract whole days from a datetime, saturating at the earliest
/// representable instant instead of overflowing chrono's +/-262,000
/// year range when a retention value is huge.
fn sub_days(at: DateTime<Utc>, days: u64) -> DateTime<Utc> {
    let days = days.min(90_000_000); // ~246,000 years, inside the range
    at.checked_sub_signed(chrono::Duration::days(days as i64))
        .unwrap_or(DateTime::<Utc>::MIN_UTC)
}

/// Subtract whole calendar months from a datetime, clamping the day to
/// the target month's length (31 January minus one month is 31 December,
/// 31 March minus one month is 28/29 February).
fn sub_months(at: DateTime<Utc>, months: u64) -> DateTime<Utc> {
    if months == 0 {
        return at;
    }
    let total = i64::from(at.year()) * 12 + (i64::from(at.month()) - 1) - months as i64;
    // `months` comes from a u32 config value, so the result always fits
    // in a real year; clamp defensively instead of panicking.
    let year = total.div_euclid(12).clamp(-262_000, 262_000) as i32;
    let month = (total.rem_euclid(12) + 1) as u32;
    let day = at.day().min(days_in_month(year, month));
    Utc.with_ymd_and_hms(year, month, day, at.hour(), at.minute(), at.second())
        .single()
        .unwrap_or(at)
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

impl CleanupStrategy for DefaultStrategy {
    fn backups_to_delete(&self, backups: &[BackupFile]) -> Vec<PathBuf> {
        if backups.is_empty() {
            return Vec::new();
        }
        // Newest first; the newest backup is never deleted.
        let mut sorted: Vec<&BackupFile> = backups.iter().collect();
        sorted.sort_by_key(|b| std::cmp::Reverse(b.created_at));
        let now = Utc::now();
        let bounds = self.boundaries(now);

        let mut keep: Vec<&BackupFile> = Vec::with_capacity(sorted.len());
        let mut delete: Vec<PathBuf> = Vec::new();
        let mut seen_days: HashSet<(i32, u32, u32)> = HashSet::new();
        let mut seen_weeks: HashSet<(i32, u32)> = HashSet::new();
        let mut seen_months: HashSet<(i32, u32)> = HashSet::new();
        let mut seen_years: HashSet<i32> = HashSet::new();

        for (index, backup) in sorted.iter().enumerate() {
            if index == 0 {
                keep.push(backup);
                continue;
            }
            let at: DateTime<Utc> = backup.created_at.into();
            let retain = if at > bounds.keep_all_until {
                true
            } else if at > bounds.daily_until {
                seen_days.insert((at.year(), at.month(), at.day()))
            } else if at > bounds.weekly_until {
                let week = at.iso_week();
                seen_weeks.insert((week.year(), week.week()))
            } else if at > bounds.monthly_until {
                seen_months.insert((at.year(), at.month()))
            } else if at > bounds.yearly_until {
                seen_years.insert(at.year())
            } else {
                false
            };
            if retain {
                keep.push(backup);
            } else {
                delete.push(backup.path.clone());
            }
        }

        // Storage cap: delete the oldest kept backups (never the newest)
        // until the total is under the cap.
        if self.max_storage_mb > 0 {
            let cap = self
                .max_storage_mb
                .saturating_mul(1024)
                .saturating_mul(1024);
            let mut total: u64 = keep
                .iter()
                .fold(0u64, |a, b| a.saturating_add(b.size_bytes));
            // `keep` is newest first, so the oldest are at the end.
            let mut index = keep.len();
            while total > cap && index > 1 {
                index -= 1;
                let victim = keep.remove(index);
                total -= victim.size_bytes;
                delete.push(victim.path.clone());
            }
        }

        delete
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    fn file(name: &str, days_ago: u64, size: u64) -> BackupFile {
        BackupFile {
            path: PathBuf::from(name),
            created_at: SystemTime::now() - Duration::from_secs(days_ago * 86_400),
            size_bytes: size,
        }
    }

    fn newest_first(files: Vec<BackupFile>) -> Vec<BackupFile> {
        let mut files = files;
        files.sort_by_key(|b| std::cmp::Reverse(b.created_at));
        files
    }

    #[test]
    fn never_deletes_the_newest_backup() {
        let strategy = DefaultStrategy {
            keep_all_days: 0,
            keep_daily_days: 0,
            keep_weekly_weeks: 0,
            keep_monthly_months: 0,
            keep_yearly_years: 0,
            max_storage_mb: 0,
        };
        let backups = newest_first(vec![file("new.zip", 0, 10), file("old.zip", 400, 10)]);
        let delete = strategy.backups_to_delete(&backups);
        assert_eq!(delete, vec![PathBuf::from("old.zip")]);
    }

    #[test]
    fn keeps_everything_inside_the_keep_all_period() {
        let strategy = DefaultStrategy::default();
        let backups = newest_first(vec![
            file("a.zip", 0, 10),
            file("b.zip", 3, 10),
            file("c.zip", 6, 10),
        ]);
        assert!(strategy.backups_to_delete(&backups).is_empty());
    }

    #[test]
    fn daily_period_keeps_one_backup_per_day() {
        let strategy = DefaultStrategy::default();
        // Two backups on the same calendar day 10 days ago (noon +/- 1h,
        // so they cannot straddle midnight), one 11 days ago: the older
        // same-day backup is deleted.
        let noon_10_days_ago = {
            let now: DateTime<Utc> = SystemTime::now().into();
            let day = now.date_naive() - chrono::Duration::days(10);
            day.and_hms_opt(12, 0, 0).unwrap().and_utc()
        };
        let late = BackupFile {
            path: PathBuf::from("late.zip"),
            created_at: (noon_10_days_ago + chrono::Duration::hours(1)).into(),
            size_bytes: 10,
        };
        let early = BackupFile {
            path: PathBuf::from("early.zip"),
            created_at: (noon_10_days_ago - chrono::Duration::hours(1)).into(),
            size_bytes: 10,
        };
        let backups = newest_first(vec![
            file("new.zip", 0, 10),
            late,
            early,
            file("day11.zip", 11, 10),
        ]);
        let delete = strategy.backups_to_delete(&backups);
        assert_eq!(delete, vec![PathBuf::from("early.zip")]);
    }

    #[test]
    fn yearly_period_drops_everything_older() {
        let strategy = DefaultStrategy::default();
        // Roughly 3 years old: past the yearly period (2 years).
        let backups = newest_first(vec![file("new.zip", 0, 10), file("old.zip", 1100, 10)]);
        let delete = strategy.backups_to_delete(&backups);
        assert_eq!(delete, vec![PathBuf::from("old.zip")]);
    }

    #[test]
    fn storage_cap_deletes_oldest_first_but_keeps_newest() {
        let strategy = DefaultStrategy {
            max_storage_mb: 1,
            ..DefaultStrategy::default()
        };
        // 400 KiB each: three kept backups total 1.2 MiB, over the 1 MiB cap.
        let backups = newest_first(vec![
            file("new.zip", 0, 400 * 1024),
            file("mid.zip", 1, 400 * 1024),
            file("old.zip", 2, 400 * 1024),
        ]);
        let delete = strategy.backups_to_delete(&backups);
        assert_eq!(delete, vec![PathBuf::from("old.zip")]);
    }

    #[test]
    fn storage_cap_never_deletes_the_only_backup() {
        let strategy = DefaultStrategy {
            max_storage_mb: 1,
            ..DefaultStrategy::default()
        };
        let backups = newest_first(vec![file("only.zip", 0, 10 * 1024 * 1024)]);
        assert!(strategy.backups_to_delete(&backups).is_empty());
    }

    #[test]
    fn empty_input_deletes_nothing() {
        assert!(DefaultStrategy::default().backups_to_delete(&[]).is_empty());
    }

    #[test]
    fn sub_months_clamps_to_month_length() {
        let at = Utc.with_ymd_and_hms(2026, 3, 31, 12, 0, 0).unwrap();
        let one_back = sub_months(at, 1);
        assert_eq!(
            (one_back.year(), one_back.month(), one_back.day()),
            (2026, 2, 28)
        );
        let thirteen_back = sub_months(at, 13);
        assert_eq!(
            (
                thirteen_back.year(),
                thirteen_back.month(),
                thirteen_back.day()
            ),
            (2025, 2, 28)
        );
    }
}
