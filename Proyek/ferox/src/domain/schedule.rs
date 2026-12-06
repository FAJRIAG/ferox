//! Domain Schedule — definisi tugas terjadwal murni (tanpa I/O).
//!
//! Dua bentuk jadwal yang didukung:
//!   - `HH:MM`          → harian pada jam tertentu (waktu lokal)
//!   - `every <N>m|Nh`  → interval berulang sejak terakhir dijalankan
//!
//! Eksekusi dilakukan oleh layer Interfaces (TUI/REPL ticker) saat ferox
//! sedang berjalan; persistensi via `ConfigStorePort::load/save_schedules`.

use chrono::{Local, TimeZone, Timelike};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScheduleSpec {
    /// Harian pada jam:menit lokal.
    DailyAt { hour: u8, minute: u8 },
    /// Interval berulang dalam menit.
    EveryMinutes(u64),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleTask {
    pub id: String,
    pub spec: ScheduleSpec,
    pub prompt: String,
    /// Unix ms eksekusi berikutnya.
    pub next_run_ms: i64,
    pub last_run_ms: Option<i64>,
    pub enabled: bool,
}

impl ScheduleSpec {
    /// Parse spesifikasi: `"09:30"`, `"every 15m"`, `"every 2h"`.
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim().to_ascii_lowercase();
        if let Some((h, m)) = s.split_once(':') {
            let hour = h.trim().parse::<u8>().ok()?;
            let minute = m.trim().parse::<u8>().ok()?;
            if hour <= 23 && minute <= 59 {
                return Some(Self::DailyAt { hour, minute });
            }
            return None;
        }
        if let Some(rest) = s.strip_prefix("every ") {
            let rest = rest.trim();
            if let Some(num) = rest.strip_suffix('m') {
                let n = num.trim().parse::<u64>().ok()?;
                if n >= 1 {
                    return Some(Self::EveryMinutes(n));
                }
                return None;
            }
            if let Some(num) = rest.strip_suffix('h') {
                let n = num.trim().parse::<u64>().ok()?;
                if n >= 1 {
                    return Some(Self::EveryMinutes(n * 60));
                }
                return None;
            }
        }
        None
    }

    pub fn as_str(&self) -> String {
        match self {
            Self::DailyAt { hour, minute } => format!("{hour:02}:{minute:02}"),
            Self::EveryMinutes(n) => format!("every {n}m"),
        }
    }

    /// Hitung eksekusi berikutnya setelah `now_ms` (murni terhadap input).
    pub fn next_run_after(&self, now_ms: i64) -> i64 {
        match self {
            Self::EveryMinutes(n) => now_ms + (*n as i64) * 60_000,
            Self::DailyAt { hour, minute } => {
                let now = Local.timestamp_millis_opt(now_ms).single().unwrap_or_default();
                let mut candidate = now
                    .with_hour((*hour).into())
                    .unwrap_or(now)
                    .with_minute((*minute).into())
                    .unwrap_or(now)
                    .with_second(0)
                    .unwrap_or(now)
                    .with_nanosecond(0)
                    .unwrap_or(now);
                if candidate <= now {
                    candidate += chrono::Duration::days(1);
                }
                candidate.timestamp_millis()
            }
        }
    }

    /// Deskripsi manusiawi untuk daftar `/schedule`.
    pub fn describe_next(&self, next_run_ms: i64) -> String {
        let dt = Local
            .timestamp_millis_opt(next_run_ms)
            .single()
            .unwrap_or_else(Local::now);
        match self {
            Self::EveryMinutes(_) => format!("tiap {} → berikutnya {}", self.as_str(), dt.format("%H:%M")),
            Self::DailyAt { .. } => {
                let day = if dt.date_naive() == Local::now().date_naive() {
                    "hari ini"
                } else if dt.date_naive() == (Local::now().date_naive() + chrono::Duration::days(1)) {
                    "besok"
                } else {
                    "tanggal lain"
                };
                format!("harian {:02}:{:02} → {} {}", dt.hour(), dt.minute(), day, dt.format("%H:%M"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_specs() {
        assert_eq!(
            ScheduleSpec::parse("09:30"),
            Some(ScheduleSpec::DailyAt { hour: 9, minute: 30 })
        );
        assert_eq!(ScheduleSpec::parse("every 15m"), Some(ScheduleSpec::EveryMinutes(15)));
        assert_eq!(ScheduleSpec::parse("every 2h"), Some(ScheduleSpec::EveryMinutes(120)));
        assert_eq!(ScheduleSpec::parse("24:00"), None);
        assert_eq!(ScheduleSpec::parse("ngaco"), None);
        assert_eq!(ScheduleSpec::parse("every 0m"), None);
    }

    #[test]
    fn daily_next_runs_tomorrow_when_past() {
        // 23:59 kemarin → 09:00 berikutnya harus di masa depan.
        let now = Local::now();
        let past = now.with_hour(23).unwrap().with_minute(59).unwrap();
        let spec = ScheduleSpec::DailyAt { hour: 9, minute: 0 };
        let next = spec.next_run_after(past.timestamp_millis());
        assert!(next > past.timestamp_millis());
    }

    #[test]
    fn interval_next_is_now_plus_duration() {
        let now = 1_700_000_000_000;
        assert_eq!(ScheduleSpec::EveryMinutes(15).next_run_after(now), now + 900_000);
    }
}
