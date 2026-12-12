use super::{AppIconChoice, DEFAULT_ICON_ID, LEGACY_ICON_ID, is_bundled};
use std::error::Error;

#[derive(serde::Serialize, serde::Deserialize)]
struct Wrapper {
    icon: AppIconChoice,
}

fn has(ids: &'static [&'static str]) -> impl Fn(&str) -> bool {
    move |id| ids.contains(&id)
}

const ICONS: &[&str] = &["creso-sand", "creso-espresso", "legacy"];

#[test]
fn follow_theme_uses_the_theme_icon_or_the_default() {
    let choice = AppIconChoice::FollowTheme;
    assert_eq!(
        choice.resolve("creso-espresso", has(ICONS)),
        "creso-espresso"
    );
    assert_eq!(choice.resolve("creso-forest", has(ICONS)), DEFAULT_ICON_ID);
    assert_eq!(choice.resolve("my-own-theme", has(ICONS)), DEFAULT_ICON_ID);
}

#[test]
fn fixed_icon_ignores_the_theme() {
    let choice = AppIconChoice::Fixed(LEGACY_ICON_ID.into());
    assert_eq!(choice.resolve("creso-espresso", has(ICONS)), LEGACY_ICON_ID);
    let removed = AppIconChoice::Fixed("creso-gone".into());
    assert_eq!(
        removed.resolve("creso-espresso", has(ICONS)),
        DEFAULT_ICON_ID
    );
}

#[test]
fn stored_values_round_trip() -> Result<(), Box<dyn Error>> {
    for icon in [
        AppIconChoice::FollowTheme,
        AppIconChoice::default(),
        AppIconChoice::Fixed(LEGACY_ICON_ID.into()),
        AppIconChoice::Fixed("creso-espresso".into()),
    ] {
        let text = toml::to_string(&Wrapper { icon: icon.clone() })?;
        assert_eq!(text.trim(), format!("icon = \"{}\"", icon.as_str()));
        let back: Wrapper = toml::from_str(&text)?;
        assert_eq!(back.icon, icon);
    }
    Ok(())
}

#[test]
fn early_names_map_to_theme_icons() -> Result<(), Box<dyn Error>> {
    let parsed: Wrapper = toml::from_str("icon = \"impasto\"")?;
    assert_eq!(parsed.icon, AppIconChoice::default());
    let parsed: Wrapper = toml::from_str("icon = \"impasto-espresso\"")?;
    assert_eq!(parsed.icon, AppIconChoice::Fixed("creso-espresso".into()));
    let parsed: Wrapper = toml::from_str("icon = \"\"")?;
    assert_eq!(parsed.icon, AppIconChoice::default());
    Ok(())
}

#[test]
fn app_config_keeps_the_choice() -> Result<(), Box<dyn Error>> {
    let config = crate::AppConfig {
        app_icon: AppIconChoice::FollowTheme,
        ..crate::AppConfig::default()
    };
    let back: crate::AppConfig = toml::from_str(&toml::to_string(&config)?)?;
    assert_eq!(back.app_icon, AppIconChoice::FollowTheme);
    let older: crate::AppConfig = toml::from_str("theme_id = \"creso-sand\"")?;
    assert_eq!(older.app_icon, AppIconChoice::default());
    Ok(())
}

#[test]
fn only_the_default_icon_is_bundled() {
    assert_eq!(AppIconChoice::default().as_str(), DEFAULT_ICON_ID);
    assert!(is_bundled(DEFAULT_ICON_ID));
    assert!(!is_bundled("creso-espresso"));
    assert!(!is_bundled(LEGACY_ICON_ID));
}
