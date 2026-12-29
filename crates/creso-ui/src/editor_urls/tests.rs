use std::error::Error;

use super::{url_definition_at, url_definition_hover, url_hover_label};
use creso_core::find_urls;
use creso_kit::component::input::Rope;
use creso_kit::{Bounds, point, px, size};
use lsp_types::HoverContents;

#[test]
fn resolves_only_the_url_at_the_supplied_offset() -> Result<(), Box<dyn Error>> {
    let line = "open https://first.example/docs or www.second.example/guide";
    let rope = Rope::from(line);
    for (marker, expected) in [
        ("first", "https://first.example/docs"),
        ("second", "https://www.second.example/guide"),
    ] {
        let offset = line.find(marker).ok_or("missing fixture URL")?;
        let destination = url_definition_at(&rope, offset).ok_or("expected location link")?;
        assert_eq!(destination.target_uri.as_str(), expected);
    }
    let between = line.find(" or ").ok_or("missing separator")? + 1;
    assert!(url_definition_at(&rope, between).is_none());
    Ok(())
}

#[test]
fn every_common_url_form_resolves_to_a_link() {
    for line in [
        "|Kitz|https://staging.example.test/region/kitz/|",
        "[https://staging.example.test/region/kitz/|Kitz]",
        "https://a.test/wiki/Österreich",
        "https://a.test/?a[]=1&b=%s",
        "https://a.test/{id}",
    ] {
        let offset = line.find("test").unwrap_or_default();
        assert!(
            url_definition_at(&Rope::from(line), offset).is_some(),
            "{line}"
        );
    }
}

#[test]
fn hover_is_shortcut_plus_open() -> Result<(), Box<dyn Error>> {
    let rope = Rope::from("see https://example.com/x");
    let offset = rope
        .to_string()
        .find("example")
        .ok_or_else(|| "missing example fixture offset".to_owned())?;
    let mut destination = url_definition_at(&rope, offset).ok_or("expected URL definition")?;
    for (shortcut, label) in [("⌘Click", "⌘Click Open"), ("Ctrl+Click", "Ctrl+Click Open")] {
        let hover = url_definition_hover(&destination, shortcut).ok_or("expected URL hover")?;
        assert_eq!(url_hover_label(&hover), Some(label));
        assert_eq!(hover.range, destination.origin_selection_range);
    }
    destination.target_uri = "file:///source.rs".parse()?;
    assert!(url_definition_hover(&destination, "⌘Click").is_none());
    Ok(())
}

#[test]
fn markdown_hover_does_not_get_a_tooltip() {
    let hover = lsp_types::Hover {
        contents: HoverContents::Markup(lsp_types::MarkupContent {
            kind: lsp_types::MarkupKind::Markdown,
            value: "`signature`".into(),
        }),
        range: None,
    };
    assert_eq!(url_hover_label(&hover), None);
}

#[test]
fn tooltip_sits_above_link_start_with_room_else_below() {
    let viewport = Bounds::new(point(px(0.), px(0.)), size(px(400.), px(300.)));
    let pointer = point(px(250.), px(62.));
    let link = Bounds::new(point(px(40.), px(50.)), size(px(0.), px(18.)));
    assert_eq!(
        super::url_tooltip_placement(Some(link), viewport, pointer),
        super::UrlTooltipPlacement {
            anchor: point(px(40.), px(50.)),
            above: true,
        }
    );
    let first_line = Bounds::new(point(px(40.), px(10.)), size(px(0.), px(18.)));
    assert_eq!(
        super::url_tooltip_placement(Some(first_line), viewport, pointer),
        super::UrlTooltipPlacement {
            anchor: point(px(40.), px(28.)),
            above: false,
        }
    );
}

#[test]
fn tooltip_falls_back_to_pointer_when_link_start_is_off_screen() {
    let viewport = Bounds::new(point(px(0.), px(0.)), size(px(400.), px(300.)));
    let pointer = point(px(250.), px(62.));
    let scrolled_left = Bounds::new(point(px(-20.), px(50.)), size(px(0.), px(18.)));
    for start in [None, Some(scrolled_left)] {
        let placement = super::url_tooltip_placement(start, viewport, pointer);
        assert_eq!(placement.anchor, pointer);
        assert!(placement.above);
    }
}

#[test]
fn immediate_detection_skips_long_lines() -> Result<(), Box<dyn Error>> {
    let short = "see https://example.com/x";
    let offset = short.find("example").ok_or("missing fixture URL")?;
    let rope = Rope::from(short);
    assert!(super::detected_url_at_capped(&rope, offset, short.len()).is_some());
    assert!(super::detected_url_at_capped(&rope, offset, short.len() - 1).is_none());

    let long = format!("{}\n{short}", "x".repeat(64));
    let offset = long.find("example").ok_or("missing fixture URL")?;
    let rope = Rope::from(long.as_str());
    let detected =
        super::detected_url_at_capped(&rope, offset, short.len()).ok_or("expected URL")?;
    assert_eq!(detected.open_url, "https://example.com/x");
    Ok(())
}

#[test]
fn finds_urls_for_decorations() {
    let urls = find_urls("see https://a.test and www.b.test");
    assert_eq!(urls.len(), 2);
}

#[test]
fn visible_sorted_slice_culls_outside_viewport_bytes() {
    let ranges = vec![0..5, 10..20, 25..35, 50..60, 80..90];
    let visible = super::visible_sorted_slice(&ranges, &(15..55), |r| r);
    assert_eq!(visible, &[10..20, 25..35, 50..60]);
    assert_eq!(
        super::visible_sorted_slice(&ranges, &(60..80), |r| r),
        &[] as &[std::ops::Range<usize>]
    );
    assert_eq!(
        super::visible_sorted_slice(&ranges, &(100..200), |r| r),
        &[] as &[std::ops::Range<usize>]
    );
}
