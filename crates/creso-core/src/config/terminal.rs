use serde::{Deserialize, Serialize};

use super::MIN_FONT_SIZE;

/// Preferences shared across terminal tabs. The shell path is machine-specific and stored separately.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct TerminalSettings {
    /// Logical pixels before the window zoom is applied.
    pub font_size: f32,
    /// History rows per terminal above the visible grid.
    pub scrollback: usize,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            font_size: 12.5,
            scrollback: Self::DEFAULT_SCROLLBACK,
        }
    }
}

impl TerminalSettings {
    /// Two rows (the PTY minimum) must fit even in the shortest panel at 70% zoom.
    pub const MAX_FONT_SIZE: f32 = 23.0;
    /// Historical PTY buffer size for new tabs.
    pub const DEFAULT_SCROLLBACK: usize = 5_000;
    /// Cap per-tab history even when reading a hand-edited configuration.
    pub const MAX_SCROLLBACK: usize = 50_000;

    /// Bounds the cell metrics and maximum history allocation.
    pub fn clamp_values(&mut self) {
        self.font_size = if self.font_size.is_finite() {
            self.font_size.clamp(MIN_FONT_SIZE, Self::MAX_FONT_SIZE)
        } else {
            Self::default().font_size
        };
        self.scrollback = self.scrollback.min(Self::MAX_SCROLLBACK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AppConfig;

    #[test]
    fn legacy_defaults_and_invalid_values() -> Result<(), Box<dyn std::error::Error>> {
        let mut config: AppConfig = toml::from_str("")?;
        assert_eq!(config.terminal, TerminalSettings::default());
        assert_eq!(config.terminal_shell, "");
        config.terminal.font_size = f32::NAN;
        config.terminal.scrollback = usize::MAX;
        config.terminal_shell = "./project-shell".into();
        config.clamp_values();
        assert!((config.terminal.font_size - 12.5).abs() < f32::EPSILON);
        assert_eq!(config.terminal.scrollback, TerminalSettings::MAX_SCROLLBACK);
        assert_eq!(config.terminal_shell, "");
        Ok(())
    }

    #[test]
    fn terminal_preferences_round_trip_but_shell_stays_local()
    -> Result<(), Box<dyn std::error::Error>> {
        let config = AppConfig {
            terminal: TerminalSettings {
                font_size: 16.0,
                scrollback: 0,
            },
            terminal_shell: "/bin/bash".into(),
            ..AppConfig::default()
        };
        let rendered = config.render_toml()?;
        let (shared, local) = rendered
            .split_once(crate::config_share::DONT_SHARE_BANNER)
            .ok_or("missing local block")?;
        assert!(!shared.contains("terminal_shell"));
        assert!(local.contains("/bin/bash"));
        let loaded: AppConfig = toml::from_str(&rendered)?;
        assert_eq!(loaded.terminal, config.terminal);
        assert_eq!(loaded.terminal_shell, config.terminal_shell);
        Ok(())
    }
}
