use creso_kit::component::ThemeSet;
use creso_kit::rgb;
use creso_remote::is_hex_color;

use super::*;

#[test]
fn maps_theme_colors_to_hex() {
    let mut colors = ThemeColor::default();
    colors.sidebar = rgb(0x21_252b).into();
    colors.background = rgb(0x28_2c34).into();
    colors.ring = rgb(0x61_afef).into();
    let theme = host_theme_from_colors("one-dark", "One Dark", true, &colors, None);
    assert_eq!(theme.id, "one-dark");
    assert_eq!(theme.background, "#21252B");
    assert_eq!(theme.surface, "#282C34");
    assert_eq!(theme.accent, "#61AFEF");
    assert!(theme.dark);
    assert!(theme.has_valid_colors());
    assert!(is_hex_color(&theme.accent_text));

    let accented = host_theme_from_colors(
        "one-dark",
        "One Dark",
        true,
        &colors,
        Some(rgb(0x8f_86e5).into()),
    );
    assert_eq!(accented.accent, "#8F86E5");
}

#[test]
fn built_in_phone_accents() -> Result<(), Box<dyn std::error::Error>> {
    use creso_kit::component::try_parse_color;

    for file in crate::theme::FILES {
        let set: ThemeSet = serde_json::from_str(file)?;
        let config = Rc::new(set.themes.into_iter().next().ok_or("missing theme")?);
        let meta = creso_core::theme::BUILTIN_THEMES
            .iter()
            .find(|meta| meta.name == config.name.as_str())
            .ok_or("unknown theme")?;
        let original = meta.active_tab_accent.map(|value| rgb(value).into());
        let theme = host_theme_from_config(meta.id, &config, original);
        let expected = original.map_or_else(|| "#528BFF".to_owned(), |color| color.to_hex());
        assert_eq!(theme.accent, expected, "{}", meta.id);
        let accent = try_parse_color(&theme.accent)?;
        assert_eq!(theme.accent_text, text_on(accent));
        for base in [&theme.background, &theme.surface] {
            assert!(
                contrast(luminance(accent), luminance(try_parse_color(base)?)) >= 3.0,
                "{}",
                meta.id
            );
        }
    }
    Ok(())
}

#[test]
fn unusable_ring_and_caret() {
    let mut colors = ThemeColor::default();
    colors.sidebar = rgb(0).into();
    colors.background = rgb(0xaa_aaaa).into();
    colors.ring = colors.sidebar;
    colors.caret = colors.background;
    colors.foreground = colors.sidebar;
    let accent = phone_accent(&colors, colors.ring);
    assert!(contrast(luminance(accent), 0.0) >= 3.0);
    assert!(contrast(luminance(accent), luminance(colors.background)) >= 3.0);
    let theme = host_theme_from_colors("custom", "Custom", false, &colors, None);
    assert_eq!(theme.accent, accent.to_hex());
}

#[test]
fn resolves_a_built_in_theme_file() -> Result<(), serde_json::Error> {
    let set: ThemeSet = serde_json::from_str(include_str!("../../../themes/creso-daylight.json"))?;
    let config = set.themes.into_iter().next().map(Rc::new);
    let theme = config.map(|config| host_theme_from_config("creso-daylight", &config, None));
    assert!(
        theme
            .as_ref()
            .is_some_and(|t| !t.dark && t.has_valid_colors())
    );
    assert_eq!(theme.map(|t| t.surface), Some("#FFFFFF".to_owned()));
    Ok(())
}

#[test]
fn accent_text_contrasts_with_accent() {
    assert_eq!(text_on(rgb(0x4f_46e5).into()), "#FFFFFF");
    assert_eq!(text_on(rgb(0x1e_3a5f).into()), "#FFFFFF");
    assert_eq!(text_on(rgb(0x38_bdf8).into()), "#000000");
    assert_eq!(text_on(rgb(0xff_ffff).into()), "#000000");
}
