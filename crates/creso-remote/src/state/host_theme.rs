//! The desktop's theme colors, mirrored to companion clients.

use tracing::warn;

use super::RemoteBridge;
use crate::protocol::{HostThemeDto, ServerEvent};

impl RemoteBridge {
    /// Returns the desktop's theme colors, if the desktop sent them.
    #[must_use]
    pub fn host_theme(&self) -> Option<HostThemeDto> {
        self.inner
            .host_theme
            .read()
            .ok()
            .and_then(|guard| guard.clone())
    }

    /// Stores the desktop's theme colors and tells connected clients when they changed.
    ///
    /// Themes with a color that is not a hex value are ignored.
    pub fn set_host_theme(&self, theme: HostThemeDto) {
        if !theme.has_valid_colors() {
            warn!(name = %theme.name, "Ignoring host theme with invalid colors");
            return;
        }
        let Ok(mut guard) = self.inner.host_theme.write() else {
            return;
        };
        if guard.as_ref() == Some(&theme) {
            return;
        }
        *guard = Some(theme.clone());
        drop(guard);
        self.broadcast(ServerEvent::HostThemeUpdated { theme });
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::*;

    fn theme(accent: &str) -> HostThemeDto {
        HostThemeDto {
            name: "Test".into(),
            dark: true,
            background: "#000000".into(),
            surface: "#111111".into(),
            surface_elevated: "#222222".into(),
            surface_hover: "#333333".into(),
            border: "#444444".into(),
            text: "#ffffff".into(),
            text_muted: "#aaaaaa".into(),
            accent: accent.into(),
            accent_text: "#000000".into(),
            ok: "#22c55e".into(),
            warn: "#f59e0b".into(),
            danger: "#ef4444".into(),
        }
    }

    #[test]
    fn broadcasts_only_changed_valid_themes() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let bridge = RemoteBridge::new(dir.path().join("devices.json"), false);
        let mut events = bridge.subscribe_events();
        assert_eq!(bridge.host_theme(), None);

        bridge.set_host_theme(theme("#38bdf8"));
        assert!(matches!(
            events.try_recv()?,
            ServerEvent::HostThemeUpdated { theme: t } if t.accent == "#38bdf8"
        ));

        bridge.set_host_theme(theme("#38bdf8"));
        bridge.set_host_theme(theme("url(x)"));
        assert!(
            events.try_recv().is_err(),
            "same or invalid theme is not sent"
        );
        assert_eq!(
            bridge.host_theme().map(|t| t.accent),
            Some("#38bdf8".to_owned())
        );

        bridge.set_host_theme(theme("#4f46e5"));
        assert!(matches!(
            events.try_recv()?,
            ServerEvent::HostThemeUpdated { theme: t } if t.accent == "#4f46e5"
        ));
        Ok(())
    }
}
