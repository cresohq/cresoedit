// Modified for creso-kit; see kit/ORIGIN.md.
use creso_kit_assets::{Assets, IconName};
use gpui::{AssetSource, IntoElement};
use std::collections::BTreeSet;

#[test]
fn every_named_icon_is_an_svg() {
    for path in IconName::ALL.iter().map(|icon| icon.path()) {
        let bytes = std::fs::read(format!("assets/{path}")).unwrap();
        assert!(
            std::str::from_utf8(&bytes).unwrap().contains("<svg"),
            "{path}"
        );
    }
}

#[test]
fn shared_names_work_without_component() {
    assert_eq!(IconName::Bookmark.path(), "icons/bookmark.svg");
    assert_eq!(IconName::Volume2.path(), "icons/volume-2.svg");
    let _ = IconName::Search.into_any_element();
    let _: gpui::AnyElement = IconName::Search.into();
}

creso_kit_assets::icon_assets!(SelectedAssets, [Search, Check]);

#[test]
fn selected_assets_only_expose_requested_icons() {
    let assets = SelectedAssets;
    assert_eq!(
        assets.list("icons/").unwrap(),
        vec!["icons/search.svg", "icons/check.svg"]
    );
    assert_eq!(assets.list("icons/se").unwrap(), vec!["icons/search.svg"]);
    for name in [IconName::Search, IconName::Check] {
        let selected = assets.load(&name.path()).unwrap().unwrap();
        assert!(matches!(selected, std::borrow::Cow::Borrowed(_)));
        assert_eq!(Some(selected), Assets.load(&name.path()).unwrap());
    }
    assert!(assets.load("").unwrap().is_none());
    assert!(assets.load("icons/bookmark.svg").unwrap().is_none());
}

creso_kit_assets::icon_assets!(pub EmptyAssets, []);

#[test]
fn empty_selection_is_a_valid_asset_source() {
    assert!(EmptyAssets.list("").unwrap().is_empty());
    assert!(EmptyAssets.load("icons/search.svg").unwrap().is_none());
}

#[test]
fn default_assets_preserve_the_component_bundle_without_the_other_icons() {
    let expected: BTreeSet<_> = include_str!("../default-icons.txt")
        .lines()
        .map(gpui::SharedString::from)
        .collect();
    let actual: BTreeSet<_> = Assets.list("icons/").unwrap().into_iter().collect();
    assert_eq!(actual, expected);
    assert!(Assets::get("icons/search.svg").is_some());
    assert!(Assets::get("icons/bookmark.svg").is_none());
    assert!(Assets.load("").unwrap().is_none());
    assert!(Assets.load("icons/bookmark.svg").is_err());
}
