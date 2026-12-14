use super::*;

fn hint(offset: usize, text: &str) -> InlineHint {
    InlineHint {
        offset,
        text: text.into(),
        side: HintSide::After,
        tone: Tone::Muted,
        tooltip: None,
        id: None,
    }
}

fn set(id: &str, items: DecorationItems) -> DecorationSet {
    DecorationSet {
        id: id.into(),
        title: None,
        command: None,
        items,
    }
}

#[test]
fn sets_use_kind_and_items_on_the_wire() -> Result<(), serde_json::Error> {
    let value = serde_json::json!({
        "id": "todo",
        "title": "TODO notes",
        "command": "open-note",
        "kind": "gutter",
        "items": [{"line": 3, "icon": "flag", "tone": "warning", "id": "n1"}]
    });
    let parsed: DecorationSet = serde_json::from_value(value.clone())?;
    assert_eq!(parsed.display_title(), "TODO notes");
    assert!(matches!(&parsed.items, DecorationItems::Gutter(items) if items.len() == 1));
    assert_eq!(serde_json::to_value(&parsed)?, value);
    let hints: DecorationSet = serde_json::from_value(serde_json::json!({
        "id": "types", "kind": "inline_hint",
        "items": [{"offset": 1, "text": ": i32", "tone": "muted"}]
    }))?;
    assert!(
        matches!(&hints.items, DecorationItems::InlineHint(items) if items.first().is_some_and(|item| item.side == HintSide::After))
    );
    let underline: DecorationSet = serde_json::from_value(serde_json::json!({
        "id": "u", "kind": "underline", "items": [{"range": {"start": 0, "end": 1}, "tone": "info"}]
    }))?;
    assert!(
        matches!(&underline.items, DecorationItems::Underline(items) if items.first().is_some_and(|item| item.style == UnderlineStyle::Solid))
    );
    Ok(())
}

#[test]
fn items_stay_inside_the_document_and_the_limits() {
    let ok = set("t", DecorationItems::InlineHint(vec![hint(4, ": u8")]));
    assert_eq!(ok.validate(4), Ok(()));
    assert!(ok.validate(3).is_err());
    let long = set(
        "t",
        DecorationItems::InlineHint(vec![hint(0, &"x".repeat(MAX_HINT_TEXT + 1))]),
    );
    assert!(long.validate(4).is_err());
    let multiline = set("t", DecorationItems::InlineHint(vec![hint(0, "a\nb")]));
    assert!(multiline.validate(4).is_err());
    let empty_range = set(
        "t",
        DecorationItems::Background(vec![Highlight {
            range: 2..2,
            tone: Tone::Info,
        }]),
    );
    assert!(empty_range.validate(4).is_err());
    let too_many = set(
        "t",
        DecorationItems::Background(vec![
            Highlight {
                range: 0..1,
                tone: Tone::Info,
            };
            MAX_DECORATION_ITEMS + 1
        ]),
    );
    assert!(too_many.validate(4).is_err());
    assert!(
        set("Bad Id", DecorationItems::Gutter(Vec::new()))
            .validate(4)
            .is_err()
    );
    let mut blank_tooltip = hint(0, "x");
    blank_tooltip.tooltip = Some(" ".into());
    assert!(
        set("t", DecorationItems::InlineHint(vec![blank_tooltip]))
            .validate(4)
            .is_err()
    );
}

#[test]
fn a_report_holds_at_most_eight_distinct_sets() {
    let sets: Vec<_> = (0..MAX_DECORATION_SETS)
        .map(|index| set(&format!("s{index}"), DecorationItems::Gutter(Vec::new())))
        .collect();
    assert_eq!(validate_sets(&sets, 0), Ok(()));
    let mut more = sets;
    more.push(set("extra", DecorationItems::Gutter(Vec::new())));
    assert!(validate_sets(&more, 0).is_err());
    let repeated = vec![
        set("a", DecorationItems::Gutter(Vec::new())),
        set("a", DecorationItems::Gutter(Vec::new())),
    ];
    assert!(validate_sets(&repeated, 0).is_err());
}
