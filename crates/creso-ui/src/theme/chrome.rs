//! Status bar and editor tab colors.
//!
//! The status bar paints `status_bar` and the editor tabs paint `tab`, `tab_foreground`, and
//! `tab_active_foreground`. A theme that does not set these keys keeps the colors CresoEdit
//! always used for them (`sidebar`, `tab_bar`, `muted.foreground`, `foreground`) instead of
//! GPUI's own fallbacks, so existing themes look the same.

use creso_kit::SharedString;
use creso_kit::component::{Theme, ThemeConfig, try_parse_color};

fn is_set(value: Option<&SharedString>) -> bool {
    value.is_some_and(|text| try_parse_color(text).is_ok())
}

/// Replaces the status bar and tab colors the theme in `config` leaves out (or sets to a color
/// that does not parse) with the app's own fallbacks. Call it after [`Theme::apply_config`].
pub(crate) fn apply_chrome_fallbacks(theme: &mut Theme, config: &ThemeConfig) {
    let colors = &config.colors;
    if !is_set(colors.status_bar.as_ref()) {
        theme.status_bar = theme.sidebar;
        theme.tokens.status_bar = theme.sidebar.into();
    }
    if !is_set(colors.tab.as_ref()) {
        theme.tab = theme.tab_bar;
        theme.tokens.tab = theme.tab_bar.into();
    }
    if !is_set(colors.tab_foreground.as_ref()) {
        theme.tab_foreground = theme.muted_foreground;
    }
    if !is_set(colors.tab_active_foreground.as_ref()) {
        theme.tab_active_foreground = theme.foreground;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use creso_kit::component::ThemeConfigColors;
    use std::rc::Rc;

    fn applied(colors: &str) -> Result<Theme, serde_json::Error> {
        let mut config = ThemeConfig::default();
        config.colors = serde_json::from_str::<ThemeConfigColors>(colors)?;
        let config = Rc::new(config);
        let mut theme = Theme::default();
        theme.apply_config(&config);
        apply_chrome_fallbacks(&mut theme, &config);
        Ok(theme)
    }

    fn color(text: &str) -> creso_kit::Hsla {
        try_parse_color(text).unwrap_or_default()
    }

    #[test]
    fn missing_keys_keep_the_app_colors() -> Result<(), serde_json::Error> {
        let theme = applied(
            r##"{"sidebar.background":"#101010","tab_bar.background":"#202020",
                "title_bar.background":"#303030","foreground":"#eeeeee",
                "muted.foreground":"#888888","tab.foreground":"bogus"}"##,
        )?;
        assert_eq!(theme.status_bar, color("#101010"));
        assert_eq!(theme.tab, color("#202020"));
        assert_eq!(theme.tab_foreground, color("#888888"));
        assert_eq!(theme.tab_active_foreground, color("#eeeeee"));
        Ok(())
    }

    #[test]
    fn keys_a_theme_sets_take_effect() -> Result<(), serde_json::Error> {
        let theme = applied(
            r##"{"sidebar.background":"#101010","tab_bar.background":"#202020",
                "status_bar.background":"#a00000","tab.background":"#00a000",
                "tab.foreground":"#0000a0","tab.active.foreground":"#a0a000"}"##,
        )?;
        assert_eq!(theme.status_bar, color("#a00000"));
        assert_eq!(theme.tab, color("#00a000"));
        assert_eq!(theme.tab_foreground, color("#0000a0"));
        assert_eq!(theme.tab_active_foreground, color("#a0a000"));
        Ok(())
    }
}
