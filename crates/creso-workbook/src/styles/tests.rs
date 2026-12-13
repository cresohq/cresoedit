use super::*;
use crate::tests::fixture::STYLES;

#[test]
fn reads_formats_fonts_and_date_kinds() -> Result<(), WorkbookError> {
    let styles = Styles::parse(STYLES.to_owned())?;
    let edits = StyleEdits::default();
    assert_eq!((styles.font_count(), styles.xf_count()), (2, 5));
    assert_eq!(styles.look(&edits, 1).0, NumberKind::Date);
    assert_eq!(styles.look(&edits, 3).0, NumberKind::Date);
    assert_eq!(styles.look(&edits, 4).0, NumberKind::Text);
    assert!(styles.look(&edits, 2).1.bold);
    assert!(!styles.look(&edits, 0).1.bold);
    assert_eq!(
        styles.look(&edits, 99),
        (NumberKind::General, FontLook::default())
    );
    Ok(())
}

#[test]
fn derives_formats_once_and_keeps_other_attributes() -> Result<(), Box<dyn std::error::Error>> {
    let styles = Styles::parse(STYLES.to_owned())?;
    let mut edits = StyleEdits::default();
    let bold = FontLook {
        bold: true,
        ..FontLook::default()
    };
    let key = StyleKey {
        base: 1,
        look: Some(bold),
        num_fmt: None,
    };
    let derived = styles.derive(&mut edits, key)?;
    assert_eq!(derived, 5);
    assert_eq!(styles.derive(&mut edits, key)?, 5, "cached");
    assert_eq!(styles.look(&edits, 5), (NumberKind::Date, bold));
    let xf = edits.xfs.first().map_or_default(|(xml, _, _)| xml.as_str());
    assert!(
        xf.contains(r#"numFmtId="164""#)
            && xf.contains(r#"fontId="2""#)
            && xf.contains(r#"applyFont="1""#)
    );
    let same = StyleKey {
        base: 2,
        look: Some(bold),
        num_fmt: None,
    };
    assert_eq!(styles.derive(&mut edits, same)?, 2, "already bold");
    assert!(
        Styles::default()
            .derive(
                &mut edits,
                StyleKey {
                    base: 0,
                    look: Some(bold),
                    num_fmt: Some(14)
                }
            )
            .is_err()
    );
    Ok(())
}

#[test]
fn restyling_a_font_keeps_children_that_do_not_change() {
    let font = r#"<font><u val="double"/><sz val="11"/></font>"#;
    let current = FontLook {
        underline: true,
        ..FontLook::default()
    };
    let wanted = FontLook {
        bold: true,
        underline: true,
        ..FontLook::default()
    };
    assert_eq!(
        restyle_font(font, current, wanted, ""),
        r#"<font><b/><u val="double"/><sz val="11"/></font>"#
    );
    assert_eq!(
        restyle_font(font, current, FontLook::default(), ""),
        r#"<font><sz val="11"/></font>"#
    );
    assert_eq!(
        restyle_font(
            "<x:font/>",
            FontLook::default(),
            FontLook {
                italic: true,
                ..FontLook::default()
            },
            "x:"
        ),
        "<x:font><x:i/></x:font>"
    );
    let off = r#"<font><b val="0"/></font>"#;
    assert_eq!(
        restyle_font(
            off,
            FontLook::default(),
            FontLook {
                bold: true,
                ..FontLook::default()
            },
            ""
        ),
        "<font><b/></font>"
    );
}
