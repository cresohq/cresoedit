use super::{all, catalog, resolve};
use creso_core::app_icon::{AppIconChoice, DEFAULT_ICON_ID, LEGACY_ICON_ID};
use creso_kit::AssetSource;
use std::error::Error;

#[test]
fn catalog_sorts_default_first_and_legacy_last() {
    let icons = catalog(
        [
            "app-icons/legacy.webp",
            "app-icons/creso-mist.webp",
            "app-icons/creso-sand.webp",
            "app-icons/creso-abyssal.webp",
            "app-icons/nested/creso-x.webp",
            "app-icons/creso-arctic.png",
            "agents/codex.png",
            "app-icons/.webp",
        ]
        .map(String::from),
    );
    let ids: Vec<&str> = icons.iter().map(|icon| icon.id.as_ref()).collect();
    assert_eq!(ids, ["creso-sand", "creso-abyssal", "creso-mist", "legacy"]);
    assert!(icons.iter().all(|icon| icon.path.ends_with(".webp")));
}

#[test]
fn embedded_icons_include_default_and_legacy() {
    let ids: Vec<&str> = all().iter().map(|icon| icon.id.as_ref()).collect();
    assert_eq!(ids.first(), Some(&DEFAULT_ICON_ID));
    assert_eq!(ids.last(), Some(&LEGACY_ICON_ID));
}

#[test]
fn every_embedded_icon_is_a_square_256_image() -> Result<(), Box<dyn Error>> {
    for icon in all() {
        let data = crate::assets::CresoAssets
            .load(&icon.path)?
            .ok_or_else(|| format!("missing app icon {}", icon.path))?;
        let image = image::load_from_memory(data.as_ref())?;
        assert_eq!((image.width(), image.height()), (256, 256), "{}", icon.path);
    }
    Ok(())
}

#[test]
fn resolve_follows_theme_and_falls_back_to_default() {
    let id = |choice: &AppIconChoice, theme: &str| resolve(choice, theme).map(|i| i.id.clone());
    assert_eq!(
        id(&AppIconChoice::FollowTheme, "a-theme-without-icon").as_deref(),
        Some(DEFAULT_ICON_ID)
    );
    let legacy = AppIconChoice::Fixed(LEGACY_ICON_ID.into());
    assert_eq!(id(&legacy, "creso-sand").as_deref(), Some(LEGACY_ICON_ID));
    assert_eq!(
        id(&AppIconChoice::FollowTheme, "creso-espresso").as_deref(),
        Some("creso-espresso")
    );
}
