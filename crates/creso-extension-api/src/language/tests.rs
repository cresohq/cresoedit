use serde_json::json;

use super::*;

fn diagnostic(range: Range<usize>) -> Diagnostic {
    Diagnostic {
        range,
        severity: Severity::Warning,
        message: "Trailing whitespace".into(),
        code: Some("trailing-whitespace".into()),
        fixes: vec![Fix {
            title: "Remove trailing whitespace".into(),
            edits: vec![Replacement {
                range: 3..5,
                text: String::new(),
            }],
        }],
    }
}

#[test]
fn reports_round_trip_with_the_documented_field_names() -> Result<(), serde_json::Error> {
    let report = Report::new(vec![diagnostic(3..5)]);
    let value = serde_json::to_value(&report)?;
    assert_eq!(
        value,
        json!({"diagnostics": [{
            "range": {"start": 3, "end": 5},
            "severity": "warning",
            "message": "Trailing whitespace",
            "code": "trailing-whitespace",
            "fixes": [{"title": "Remove trailing whitespace",
                       "edits": [{"range": {"start": 3, "end": 5}, "text": ""}]}],
        }]})
    );
    assert_eq!(serde_json::from_value::<Report>(value)?, report);
    // An empty answer keeps the current problems.
    assert_eq!(
        serde_json::from_value::<Report>(json!({}))?,
        Report::default()
    );
    assert_eq!(
        serde_json::from_value::<TextScope>(json!("full"))?,
        TextScope::Full
    );
    Ok(())
}

#[test]
fn validation_bounds_ranges_messages_codes_and_fixes() {
    assert!(Report::default().validate(0).is_ok());
    assert!(Report::new(vec![diagnostic(3..5)]).validate(5).is_ok());
    assert!(Report::new(vec![diagnostic(3..6)]).validate(5).is_err());
    let reversed = Range { start: 4, end: 3 };
    assert!(diagnostic(reversed).validate(5).is_err());

    let mut long = diagnostic(0..1);
    long.message = "x".repeat(MAX_MESSAGE + 1);
    assert!(long.validate(5).is_err());
    long.message = "x".repeat(MAX_MESSAGE);
    assert!(long.validate(5).is_ok());

    let mut code = diagnostic(0..1);
    code.code = Some("two\nlines".into());
    assert!(code.validate(5).is_err());

    let mut fixes = diagnostic(0..1);
    fixes.fixes = std::iter::repeat_n(fixes.fixes.clone(), MAX_FIXES + 1)
        .flatten()
        .collect();
    assert!(fixes.validate(5).is_err());

    let edits = |edits| Fix {
        title: "Fix".into(),
        edits,
    };
    let mut overlapping = diagnostic(0..1);
    overlapping.fixes = vec![edits(vec![
        Replacement {
            range: 0..3,
            text: "a".into(),
        },
        Replacement {
            range: 2..4,
            text: "b".into(),
        },
    ])];
    assert!(overlapping.validate(5).is_err());
    overlapping.fixes = vec![edits(Vec::new())];
    assert!(overlapping.validate(5).is_err());

    let too_many = Report::new(vec![diagnostic(0..1); MAX_DIAGNOSTICS + 1]);
    assert!(too_many.validate(5).is_err());
}

#[test]
fn hover_text_is_bounded() {
    let hover = |text: String| Hover {
        text,
        markdown: true,
    };
    assert!(hover("**hi**".into()).validate().is_ok());
    assert!(hover(" ".into()).validate().is_err());
    assert!(hover("x".repeat(MAX_HOVER + 1)).validate().is_err());
}
