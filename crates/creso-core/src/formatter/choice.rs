//! Which formatter runs for a language when the built-in formatter and formatters from
//! extensions are available. Pure: the caller lists what is installed.

/// Choice id of the built-in formatter in [`crate::config::AppConfig::formatters`].
pub const BUILTIN: &str = "builtin";

/// Choice id of an extension formatter: `<extension id>/<tool id>`.
#[must_use]
pub fn extension_formatter_id(extension: &str, tool: &str) -> String {
    format!("{extension}/{tool}")
}

/// The formatter that runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatterPick {
    /// The built-in formatter of the language.
    Builtin,
    /// The extension formatter at this index of the given list.
    Extension(usize),
    /// Several extension formatters and no built-in one, and the user picked none of them.
    Ambiguous,
    /// No formatter at all.
    None,
}

/// Picks the formatter for a language.
///
/// `builtin` is whether the language has a built-in formatter, `extensions` the choice ids of
/// the installed extension formatters, and `picked` the user's choice. A choice that is still
/// installed wins. Otherwise the built-in formatter keeps running, so installing an extension
/// changes nothing until the user picks it; without one, a single extension formatter runs.
#[must_use]
pub fn pick_formatter(builtin: bool, extensions: &[&str], picked: Option<&str>) -> FormatterPick {
    if let Some(picked) = picked {
        if picked == BUILTIN && builtin {
            return FormatterPick::Builtin;
        }
        if let Some(index) = extensions.iter().position(|id| *id == picked) {
            return FormatterPick::Extension(index);
        }
    }
    match extensions {
        _ if builtin => FormatterPick::Builtin,
        [] => FormatterPick::None,
        [_] => FormatterPick::Extension(0),
        _ => FormatterPick::Ambiguous,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_formatter_stays_until_an_extension_is_picked() {
        let extensions = ["a.fmt/fmt", "b.fmt/fmt"];
        assert_eq!(
            pick_formatter(true, &extensions, None),
            FormatterPick::Builtin
        );
        assert_eq!(
            pick_formatter(true, &extensions, Some("b.fmt/fmt")),
            FormatterPick::Extension(1)
        );
        assert_eq!(
            pick_formatter(true, &extensions, Some(BUILTIN)),
            FormatterPick::Builtin
        );
        // A removed extension falls back to the default.
        assert_eq!(
            pick_formatter(true, &extensions, Some("gone/fmt")),
            FormatterPick::Builtin
        );
    }

    #[test]
    fn without_a_built_in_formatter_a_single_extension_runs() {
        assert_eq!(pick_formatter(false, &[], None), FormatterPick::None);
        assert_eq!(
            pick_formatter(false, &[], Some(BUILTIN)),
            FormatterPick::None
        );
        assert_eq!(
            pick_formatter(false, &["a/fmt"], Some(BUILTIN)),
            FormatterPick::Extension(0)
        );
        assert_eq!(
            pick_formatter(false, &["a/fmt", "b/fmt"], None),
            FormatterPick::Ambiguous
        );
        assert_eq!(
            pick_formatter(false, &["a/fmt", "b/fmt"], Some("b/fmt")),
            FormatterPick::Extension(1)
        );
        assert_eq!(extension_formatter_id("a.fmt", "fmt"), "a.fmt/fmt");
    }
}
