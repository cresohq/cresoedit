//! Local History preferences: whether file versions are recorded, and how long and how much of
//! them each project keeps.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Days of history kept by default.
pub const DEFAULT_KEEP_DAYS: u32 = 14;
/// Stored history per project by default, in MB (MiB).
pub const DEFAULT_MAX_SIZE_MB: u64 = 512;

/// Values offered by the **Keep for** stepper, in days.
pub const KEEP_DAYS_STEPS: &[u32] = &[1, 2, 3, 7, 14, 30, 60, 90, 180, 365];
/// Values offered by the **Maximum size per project** stepper, in MB.
pub const MAX_SIZE_MB_STEPS: &[u64] = &[64, 128, 256, 512, 1024, 2048, 4096, 8192, 16384];

const BYTES_PER_MB: u64 = 1024 * 1024;

/// Local History settings (`local_history` in `config.toml`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalHistorySettings {
    /// Whether file changes and agent edits are recorded.
    pub enabled: bool,
    /// Versions and agent turns older than this many days are dropped.
    pub keep_days: u32,
    /// Stored history per project beyond this size is dropped, oldest first (MB).
    pub max_size_mb: u64,
}

impl Default for LocalHistorySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            keep_days: DEFAULT_KEEP_DAYS,
            max_size_mb: DEFAULT_MAX_SIZE_MB,
        }
    }
}

impl LocalHistorySettings {
    /// Keeps the limits inside the range the steppers offer.
    pub fn clamp_values(&mut self) {
        self.keep_days = clamp_to_steps(KEEP_DAYS_STEPS, self.keep_days, DEFAULT_KEEP_DAYS);
        self.max_size_mb = clamp_to_steps(MAX_SIZE_MB_STEPS, self.max_size_mb, DEFAULT_MAX_SIZE_MB);
    }

    /// How long versions are kept.
    #[must_use]
    pub fn max_age(&self) -> Duration {
        Duration::from_hours(u64::from(self.keep_days).saturating_mul(24))
    }

    /// Stored size per project, in bytes.
    #[must_use]
    pub const fn max_total_bytes(&self) -> u64 {
        self.max_size_mb.saturating_mul(BYTES_PER_MB)
    }

    /// Moves **Keep for** one step up or down.
    pub fn step_keep_days(&mut self, up: bool) {
        self.keep_days = step(KEEP_DAYS_STEPS, self.keep_days, up);
    }

    /// Moves **Maximum size per project** one step up or down.
    pub fn step_max_size(&mut self, up: bool) {
        self.max_size_mb = step(MAX_SIZE_MB_STEPS, self.max_size_mb, up);
    }

    /// **Keep for** as shown in Settings (`1 day`, `14 days`).
    #[must_use]
    pub fn keep_label(&self) -> String {
        if self.keep_days == 1 {
            String::from("1 day")
        } else {
            format!("{} days", self.keep_days)
        }
    }

    /// **Maximum size per project** as shown in Settings (`512 MB`, `2 GB`).
    #[must_use]
    pub fn max_size_label(&self) -> String {
        if self.max_size_mb >= 1024 && self.max_size_mb.is_multiple_of(1024) {
            format!("{} GB", self.max_size_mb / 1024)
        } else {
            format!("{} MB", self.max_size_mb)
        }
    }
}

/// Disk space as shown in Settings (`0 KB`, `12.3 MB`, `1.5 GB`).
#[must_use]
pub fn format_disk_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const GB: u64 = 1024 * BYTES_PER_MB;
    #[expect(
        clippy::cast_precision_loss,
        reason = "one decimal of a display value; sizes stay far below 2^52 bytes"
    )]
    let scaled = |unit: u64| bytes as f64 / unit as f64;
    if bytes >= GB {
        format!("{:.1} GB", scaled(GB))
    } else if bytes >= BYTES_PER_MB {
        format!("{:.1} MB", scaled(BYTES_PER_MB))
    } else {
        format!("{} KB", bytes.div_ceil(KB))
    }
}

fn clamp_to_steps<T: Copy + Ord>(steps: &[T], value: T, fallback: T) -> T {
    match (steps.first(), steps.last()) {
        (Some(&min), Some(&max)) => value.clamp(min, max),
        _ => fallback,
    }
}

/// The next step above or below `current`; values between steps move to the neighbouring step.
fn step<T: Copy + Ord>(steps: &[T], current: T, up: bool) -> T {
    let next = if up {
        steps.iter().find(|&&value| value > current)
    } else {
        steps.iter().rev().find(|&&value| value < current)
    };
    next.copied().unwrap_or(current)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{LocalHistorySettings, format_disk_size};

    #[test]
    fn defaults_keep_todays_limits() {
        let settings = LocalHistorySettings::default();
        assert!(settings.enabled);
        assert_eq!(settings.max_age(), Duration::from_hours(14 * 24));
        assert_eq!(settings.max_total_bytes(), 512 * 1024 * 1024);
    }

    #[test]
    fn steps_move_through_the_offered_values_and_stop_at_the_ends() {
        let mut settings = LocalHistorySettings::default();
        settings.step_keep_days(true);
        assert_eq!(settings.keep_days, 30);
        settings.keep_days = 10;
        settings.step_keep_days(false);
        assert_eq!(settings.keep_days, 7);
        settings.keep_days = 365;
        settings.step_keep_days(true);
        assert_eq!(settings.keep_days, 365);
        settings.max_size_mb = 64;
        settings.step_max_size(false);
        assert_eq!(settings.max_size_mb, 64);
        settings.step_max_size(true);
        assert_eq!(settings.max_size_mb, 128);
    }

    #[test]
    fn clamps_values_from_the_config_file() {
        let mut settings = LocalHistorySettings {
            enabled: false,
            keep_days: 0,
            max_size_mb: u64::MAX,
        };
        settings.clamp_values();
        assert_eq!(settings.keep_days, 1);
        assert_eq!(settings.max_size_mb, 16384);
        assert!(!settings.enabled);
        settings.keep_days = 45;
        settings.clamp_values();
        assert_eq!(settings.keep_days, 45);
    }

    #[test]
    fn labels_read_naturally() {
        let mut settings = LocalHistorySettings {
            keep_days: 1,
            max_size_mb: 2048,
            ..LocalHistorySettings::default()
        };
        assert_eq!(settings.keep_label(), "1 day");
        assert_eq!(settings.max_size_label(), "2 GB");
        settings.keep_days = 14;
        settings.max_size_mb = 512;
        assert_eq!(settings.keep_label(), "14 days");
        assert_eq!(settings.max_size_label(), "512 MB");
        assert_eq!(format_disk_size(0), "0 KB");
        assert_eq!(format_disk_size(1500), "2 KB");
        assert_eq!(format_disk_size(3 * 1024 * 1024 / 2), "1.5 MB");
        assert_eq!(format_disk_size(2 * 1024 * 1024 * 1024), "2.0 GB");
    }
}
