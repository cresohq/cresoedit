// Modified for creso-kit; see kit/ORIGIN.md.
use creso_kit::{AssetSource, IntoElement, ParentElement, assets::IconName};

creso_kit::assets::icon_assets!(AppAssets, [Search, Check]);

#[test]
fn assets_are_usable_through_kit_without_component() {
    let _ = creso_kit::div().child(IconName::Search).into_any_element();
    assert!(AppAssets.load(&IconName::Search.path()).unwrap().is_some());
    assert!(
        AppAssets
            .load(&IconName::Bookmark.path())
            .unwrap()
            .is_none()
    );
}
