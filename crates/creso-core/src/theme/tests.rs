use super::{BUILTIN_THEMES, Rgb24, ThemeAppearance, ThemeCategory};
use std::collections::BTreeSet;

fn luminance(rgb: u32) -> f64 {
    let channel = |shift: u32| {
        let value = f64::from((rgb >> shift) & 0xff) / 255.0;
        if value <= 0.03928 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.0722f64.mul_add(
        channel(0),
        0.2126f64.mul_add(channel(16), 0.7152 * channel(8)),
    )
}

/// PowerShell and many command-line tools print text in "bright black".
#[test]
fn terminal_gray_is_readable_in_every_builtin() {
    for meta in BUILTIN_THEMES {
        let background = luminance(meta.preview_swatches[0]);
        let gray = luminance(meta.ansi.0[8]);
        let contrast = (background.max(gray) + 0.05) / (background.min(gray) + 0.05);
        assert!(contrast >= 4.5, "{}: {contrast:.2}", meta.id);
    }
}

#[test]
fn appearance_selects_a_builtin_of_the_same_mode() -> Result<(), serde_json::Error> {
    for (wire, mode) in [
        ("\"dark\"", ThemeAppearance::Dark),
        ("\"light\"", ThemeAppearance::Light),
    ] {
        let appearance: ThemeAppearance = serde_json::from_str(wire)?;
        assert_eq!(appearance, mode);
        let mut defaults = BUILTIN_THEMES
            .iter()
            .filter(|meta| meta.id == mode.default_id());
        assert_eq!(defaults.next().map(|meta| meta.appearance), Some(mode));
        assert!(defaults.next().is_none());
    }
    assert!(serde_json::from_str::<ThemeAppearance>("\"sepia\"").is_err());
    Ok(())
}

#[test]
fn category_roundtrips_and_matches_builtin_invariants() -> Result<(), serde_json::Error> {
    for (wire, expected, label) in [
        ("\"dark\"", ThemeCategory::Dark, "Dark"),
        ("\"light\"", ThemeCategory::Light, "Light"),
        ("\"matte\"", ThemeCategory::Matte, "Matte"),
    ] {
        let parsed: ThemeCategory = serde_json::from_str(wire)?;
        assert_eq!(parsed, expected);
        assert_eq!(parsed.label(), label);
    }
    assert_eq!(ThemeCategory::from_is_dark(true), ThemeCategory::Dark);
    assert_eq!(ThemeCategory::from_is_dark(false), ThemeCategory::Light);
    assert!(serde_json::from_str::<ThemeCategory>("\"frosted\"").is_err());

    let mut ids = BTreeSet::new();
    let mut names = BTreeSet::new();
    for meta in BUILTIN_THEMES {
        assert!(ids.insert(meta.id), "duplicate theme id {}", meta.id);
        assert!(
            names.insert(meta.name),
            "duplicate theme name {}",
            meta.name
        );
        if meta.category == ThemeCategory::Matte {
            assert_eq!(meta.appearance, ThemeAppearance::Light);
        }
    }
    let matte_count = BUILTIN_THEMES
        .iter()
        .filter(|meta| meta.category == ThemeCategory::Matte)
        .count();
    assert_eq!(matte_count, 6);
    Ok(())
}

#[test]
fn rgb_deserializes_only_full_prefixed_hex_colors() -> Result<(), serde_json::Error> {
    let color: Rgb24 = serde_json::from_value("#01aBcD".into())?;
    assert_eq!(color.value(), 0x0001_abcd);
    for invalid in [
        "01abcd",
        "#abc",
        "#01abcdff",
        "#+1abcd",
        "#xxabcd",
        "#éabcd",
        " #01abcd",
    ] {
        assert!(
            serde_json::from_value::<Rgb24>(invalid.into()).is_err(),
            "{invalid}"
        );
    }
    Ok(())
}
