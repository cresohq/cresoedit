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
        "icons/regex.svg",
        "icons/whole-word.svg",
        // The areas and the archive of the AI workspace's chat sidebar.
        "icons/git-pull-request.svg",
        "icons/workflow.svg",
        "icons/play.svg",
        "icons/calendar-clock.svg",
        "icons/chevron-right.svg",
        "icons/chevron-down.svg",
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
        let image = load_provider_icon(provider)?;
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

fn load_provider_icon(provider: creso_agents::ProviderId) -> gpui_kit::Result<image::RgbaImage> {
    let path = format!("agents/{}.png", provider.as_str());
    let data = CresoAssets.load(&path)?.ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("missing PNG icon for {provider}"),
        )
    })?;
    let image = image::load_from_memory(data.as_ref()).map_err(|error| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("invalid PNG for {provider}: {error}"),
        )
    })?;
    Ok(image.into_rgba8())
}

/// Longest side of the mark drawn on an icon's plate: the opaque pixels that clearly differ
/// from the plate color, sampled just inside the plate's top edge. `None` without a plate.
fn mark_extent(image: &image::RgbaImage) -> Option<u32> {
    let plate = image.get_pixel_checked(32, 9)?.0;
    if plate[3] < 250 {
        return None;
    }
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (u32::MAX, u32::MAX, 0_u32, 0_u32);
    for (x, y, pixel) in image.enumerate_pixels() {
        let [r, g, b, a] = pixel.0;
        let distance = u32::from(r.abs_diff(plate[0]))
            + u32::from(g.abs_diff(plate[1]))
            + u32::from(b.abs_diff(plate[2]));
        if a >= 128 && distance >= 96 {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }
    (max_x >= min_x).then(|| (max_x - min_x + 1).max(max_y - min_y + 1))
}

/// Every provider mark sits on a plate and reads about the same size, so a bare mark that
/// fills the whole box (Claude) no longer looks bigger than a plated one (Cursor) on dark themes.
#[test]
fn agent_provider_marks_share_optical_size() -> gpui_kit::Result<()> {
    const MIN_MARK: u32 = 28;
    const MAX_MARK: u32 = 46;

    for provider in creso_agents::ALL_PROVIDERS {
        let image = load_provider_icon(provider)?;
        let extent = mark_extent(&image);
        assert!(
            extent.is_some_and(|extent| (MIN_MARK..=MAX_MARK).contains(&extent)),
            "{provider} mark must sit on a plate and span {MIN_MARK}..={MAX_MARK}px, got {extent:?}"
        );
    }
    let claude = mark_extent(&load_provider_icon(creso_agents::ProviderId::Claude)?);
    let cursor = mark_extent(&load_provider_icon(creso_agents::ProviderId::Cursor)?);
    assert!(
        cursor >= claude,
        "Cursor's mark must not read smaller than Claude's"
    );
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
        IconName::Pause,
        IconName::Pencil,
        IconName::Play,
        IconName::Puzzle,
        IconName::Trash,
        IconName::Volume2,
        IconName::VolumeX,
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

/// Every icon named in the UI sources must load, or it renders as an empty slot.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "test scans the crate sources on the test thread"
)]
fn every_icon_used_in_the_ui_is_embedded() -> Result<(), Box<dyn std::error::Error>> {
    use gpui_kit::assets::IconName;

    fn collect(dir: &std::path::Path, out: &mut Vec<String>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            if path.is_dir() {
                collect(&path, out)?;
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                out.push(std::fs::read_to_string(&path)?);
            }
        }
        Ok(())
    }

    let mut sources = Vec::new();
    collect(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut sources,
    )?;
    let mut missing = Vec::new();
    for icon in IconName::ALL {
        let name = format!("{icon:?}");
        let used = sources.iter().any(|source| {
            ["LucideIcon::", "IconName::"].iter().any(|prefix| {
                source
                    .match_indices(&format!("{prefix}{name}"))
                    .any(|(at, hit)| {
                        !source[at + hit.len()..]
                            .starts_with(|ch: char| ch.is_ascii_alphanumeric() || ch == '_')
                    })
            })
        });
        if used && CresoAssets.load(icon.path().as_ref())?.is_none() {
            missing.push(name);
        }
    }
    assert!(
        missing.is_empty(),
        "icons used but not embedded: {missing:?}"
    );
    Ok(())
}
