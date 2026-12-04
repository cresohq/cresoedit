
use gpui_kit::AssetSource;

use super::CresoAssets;

#[test]
fn sidebar_cursor_icons_are_embedded() -> gpui_kit::Result<()> {
    for path in [
        "sidebar/files.svg",
        "sidebar/search.svg",
        "sidebar/folder.svg",
        "sidebar/source-control.svg",
        "icons/file-plus.svg",
        "icons/folder-plus.svg",
        "icons/list-collapse.svg",
    ] {
        assert!(
            CresoAssets.load(path)?.is_some_and(|data| !data.is_empty()),
            "missing sidebar icon asset: {path}"
        );
    }
    Ok(())
}

#[test]
fn agent_provider_icons_are_embedded() -> gpui_kit::Result<()> {
    for provider in creso_agents::ALL_PROVIDERS {
        let path = format!("agents/{}.png", provider.as_str());
        assert!(
            CresoAssets
                .load(&path)?
                .is_some_and(|data| data.starts_with(b"\x89PNG\r\n\x1a\n")),
            "missing PNG icon for {provider}"
        );
    }
    Ok(())
}

/// Provider icons share one canvas and content box so dock/settings pills stay even.
#[test]
fn agent_provider_icons_share_uniform_frame() -> gpui_kit::Result<()> {
    const CANVAS: u32 = 64;
    const INSET: u32 = 6;
    const PLATE: u32 = CANVAS - 2 * INSET;

    for provider in creso_agents::ALL_PROVIDERS {
        let path = format!("agents/{}.png", provider.as_str());
        let data = CresoAssets.load(&path)?.ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("missing PNG icon for {provider}"),
            )
        })?;
        let image = image::load_from_memory(data.as_ref())
            .map_err(|error| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("invalid PNG for {provider}: {error}"),
                )
            })?
            .into_rgba8();
        assert_eq!(
            (image.width(), image.height()),
            (CANVAS, CANVAS),
            "{provider} icon must be {CANVAS}×{CANVAS}"
        );

        let mut min_x = CANVAS;
        let mut min_y = CANVAS;
        let mut max_x = 0_u32;
        let mut max_y = 0_u32;
        let mut found = false;
        for (x, y, pixel) in image.enumerate_pixels() {
            if pixel.0[3] > 0 {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
        assert!(found, "{provider} icon has no opaque pixels");
        let width = max_x - min_x + 1;
        let height = max_y - min_y + 1;
        assert_eq!(
            (min_x, min_y, width, height),
            (INSET, INSET, PLATE, PLATE),
            "{provider} content box must be {PLATE}×{PLATE} with {INSET}px inset"
        );
    }
    Ok(())
}

#[test]
fn additional_control_icons_are_embedded() -> gpui_kit::Result<()> {
    use gpui_kit::assets::IconName;

    for icon in [
        IconName::Clock,
        IconName::KeyRound,
        IconName::ListCollapse,
        IconName::NotebookPen,
        IconName::Package,
        IconName::Pencil,
        IconName::Puzzle,
        IconName::Trash,
        IconName::Volume2,
        IconName::X,
    ] {
        let path = icon.path();
        assert!(
            CresoAssets
                .load(path.as_ref())?
                .is_some_and(|data| !data.is_empty()),
            "missing control icon asset: {path}"
        );
    }
    Ok(())
}
