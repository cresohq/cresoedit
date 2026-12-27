//! The texts of the CresoEdit interface in every language.
//!
//! The texts live in `locales/<language>/<area>.toml` and become constant tables at build time, so
//! nothing is read or parsed at runtime and a lookup is one array access. Views use [`tr!`] and
//! [`tr_n!`]; an unknown key or a wrong placeholder does not compile. See `docs/translating.md`.

mod format;
mod plural;

use std::fmt::Display;
use std::sync::atomic::{AtomicUsize, Ordering};

pub use self::plural::Count;
use self::plural::PluralRule;

include!(concat!(env!("OUT_DIR"), "/texts.rs"));

/// Index of the active language in [`LANGUAGES`]. English is 0.
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

struct KeyData {
    name: &'static str,
    /// Sorted names of the `{placeholders}`.
    placeholders: &'static [&'static str],
    plural: bool,
}

struct LanguageData {
    code: &'static str,
    name: &'static str,
    plural: PluralRule,
    component_locale: &'static str,
    /// The system languages this one is the first choice for.
    system_locales: &'static [&'static str],
    /// One text per entry of [`KEYS`], in the same order.
    texts: &'static [Text],
}

#[derive(Clone, Copy)]
enum Text {
    Plain(&'static str),
    /// The forms one, few, many, and other.
    Plural(&'static [&'static str; 4]),
}

/// A language the interface is available in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Language(usize);

impl Language {
    /// Every language, English first. Debug builds add a pseudo language that marks each text.
    pub fn all() -> impl ExactSizeIterator<Item = Self> {
        (0..LANGUAGES.len()).map(Self)
    }

    /// The language with this code (the name of its folder in `locales/`).
    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        LANGUAGES
            .iter()
            .position(|language| language.code.eq_ignore_ascii_case(code))
            .map(Self)
    }

    /// The language for a system set to `locale`, such as `zh-Hans-DE` or `zh_CN.UTF-8`.
    #[must_use]
    pub fn for_system_locale(locale: &str) -> Option<Self> {
        let tag = locale.split(['.', '@']).next()?.replace('_', "-");
        LANGUAGES
            .iter()
            .position(|language| {
                let mut known = language.system_locales.iter();
                known.any(|known| starts_with_subtags(&tag, known))
            })
            .map(Self)
    }

    /// The language the interface shows now.
    #[must_use]
    pub fn active() -> Self {
        Self(ACTIVE.load(Ordering::Relaxed))
    }

    /// Makes this the language of every later lookup. The caller redraws the windows.
    pub fn activate(self) {
        ACTIVE.store(self.0, Ordering::Relaxed);
    }

    /// The code stored in the settings, such as `en`.
    #[must_use]
    pub fn code(self) -> &'static str {
        self.data().map_or("", |data| data.code)
    }

    /// The name of the language in the language itself.
    #[must_use]
    pub fn name(self) -> &'static str {
        self.data().map_or("", |data| data.name)
    }

    /// The locale for the texts of the UI component library.
    #[must_use]
    pub fn component_locale(self) -> &'static str {
        self.data().map_or("en", |data| data.component_locale)
    }

    fn data(self) -> Option<&'static LanguageData> {
        LANGUAGES.get(self.0)
    }

    fn text(self, key: Key, count: Option<u64>) -> &'static str {
        let Some(data) = self.data() else { return "" };
        match data.texts.get(key.0) {
            Some(Text::Plain(text)) => text,
            Some(Text::Plural(forms)) => {
                let form = count.map_or(plural::OTHER, |count| data.plural.form(count));
                forms.get(form).copied().unwrap_or_default()
            }
            None => "",
        }
    }
}

/// Whether the language tag starts with every subtag of `prefix`: `en-US` with `en`, `eng` not.
fn starts_with_subtags(tag: &str, prefix: &str) -> bool {
    let mut subtags = tag.split('-');
    prefix.split('-').all(|wanted| {
        subtags
            .next()
            .is_some_and(|subtag| subtag.eq_ignore_ascii_case(wanted))
    })
}

/// A text of the interface, independent of the language. Written as [`tr_key!`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key(usize);

impl Key {
    /// The key of a text without placeholders.
    ///
    /// # Panics
    ///
    /// While compiling, for an unknown key or a text with placeholders or plural forms.
    #[must_use]
    pub const fn plain(name: &str) -> Self {
        let key = Self::template(name);
        assert!(
            data(key.0).placeholders.is_empty(),
            "this text has placeholders: pass their values, or use tr_template!"
        );
        key
    }

    /// The key of a text whose placeholders another function fills in.
    ///
    /// # Panics
    ///
    /// While compiling, for an unknown key or a text with plural forms.
    #[must_use]
    pub const fn template(name: &str) -> Self {
        let key = Self::existing(name);
        assert!(!data(key.0).plural, "this text has plural forms: use tr_n!");
        key
    }

    /// The key of a text with exactly these placeholders.
    ///
    /// # Panics
    ///
    /// While compiling, for an unknown key, other placeholders, or a text with plural forms.
    #[must_use]
    pub const fn with_values(name: &str, values: &[&str]) -> Self {
        let key = Self::template(name);
        key.assert_values(values);
        key
    }

    /// The key of a text with plural forms and exactly these placeholders.
    ///
    /// # Panics
    ///
    /// While compiling, for an unknown key, other placeholders, or a text without plural forms.
    #[must_use]
    pub const fn plural(name: &str, values: &[&str]) -> Self {
        let key = Self::existing(name);
        assert!(data(key.0).plural, "this text has no plural forms: use tr!");
        key.assert_values(values);
        key
    }

    const fn existing(name: &str) -> Self {
        let index = find(name);
        assert!(index < KEYS.len(), "this key is not in locales/en");
        Self(index)
    }

    const fn assert_values(self, values: &[&str]) {
        assert!(
            same_names(data(self.0).placeholders, values),
            "the values do not match the placeholders in locales/en"
        );
    }

    /// The text in the active language.
    #[must_use]
    pub fn text(self) -> &'static str {
        Language::active().text(self, None)
    }

    /// The English text, for agents and for searches that find a label in both languages.
    #[must_use]
    pub fn english(self) -> &'static str {
        Language::default().text(self, None)
    }

    /// Whether `text` is this text in any language. Saved chats and open notices keep the
    /// language they were written in.
    #[must_use]
    pub fn matches(self, text: &str) -> bool {
        self.matches_with(text, &[])
    }

    /// Whether `text` is this text with `values` filled in, in any language.
    #[must_use]
    pub fn matches_with(self, text: &str, values: &[(&str, &dyn Display)]) -> bool {
        Language::all()
            .any(|language| format::substitute(language.text(self, None), values) == text)
    }

    /// The text in the active language with its placeholders replaced.
    #[must_use]
    pub fn format(self, values: &[(&str, &dyn Display)]) -> String {
        format::substitute(self.text(), values)
    }

    /// The plural form for `count` in the active language with its placeholders replaced.
    #[must_use]
    pub fn format_count(self, count: u64, values: &[(&str, &dyn Display)]) -> String {
        format::substitute(Language::active().text(self, Some(count)), values)
    }
}

/// The active language's text for a label that a library crate returns in English.
///
/// The labels are listed in `locales/en/library.toml`. An unlisted label is returned as it is.
#[must_use]
pub fn library_text(english: &str) -> &str {
    library_text_in(Language::active(), english)
}

fn library_text_in(language: Language, english: &str) -> &str {
    if language == Language::default() {
        return english;
    }
    let first = KEYS.partition_point(|key| key.name < "library.");
    KEYS.iter()
        .enumerate()
        .skip(first)
        .take_while(|(_, key)| key.name.starts_with("library."))
        .map(|(index, _)| Key(index))
        .find(|key| Language::default().text(*key, None) == english)
        .map_or(english, |key| language.text(key, None))
}

#[expect(
    clippy::indexing_slicing,
    reason = "`get` is not const; every index comes from `find`, and a wrong one fails to compile"
)]
const fn data(index: usize) -> &'static KeyData {
    &KEYS[index]
}

/// Binary search in [`KEYS`]; `KEYS.len()` when the key does not exist.
const fn find(name: &str) -> usize {
    let (mut low, mut high) = (0, KEYS.len());
    while low < high {
        let middle = low + (high - low) / 2;
        match compare(data(middle).name, name) {
            0 => return middle,
            order if order < 0 => low = middle + 1,
            _ => high = middle,
        }
    }
    KEYS.len()
}

/// Negative, zero, or positive like `strcmp`: the `Ord` methods are not const.
const fn compare(a: &str, b: &str) -> i32 {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a.split_first(), b.split_first()) {
            (Some((x, rest_a)), Some((y, rest_b))) => {
                if *x != *y {
                    return if *x < *y { -1 } else { 1 };
                }
                (a, b) = (rest_a, rest_b);
            }
            (None, None) => return 0,
            (None, Some(_)) => return -1,
            (Some(_), None) => return 1,
        }
    }
}

const fn same_names(expected: &[&str], values: &[&str]) -> bool {
    if expected.len() != values.len() {
        return false;
    }
    let mut rest = expected;
    while let Some((name, tail)) = rest.split_first() {
        if !contains(values, name) {
            return false;
        }
        rest = tail;
    }
    true
}

const fn contains(names: &[&str], name: &str) -> bool {
    let mut rest = names;
    while let Some((first, tail)) = rest.split_first() {
        if compare(first, name) == 0 {
            return true;
        }
        rest = tail;
    }
    false
}

/// A text in the active language: `tr!("git.commit.title")` is a `&'static str`, and
/// `tr!("git.commit.done", branch, count = files.len())` fills in `{branch}` and `{count}` and
/// returns a `String`.
#[macro_export]
macro_rules! tr {
    ($key:literal $(,)?) => {
        $crate::tr_key!($key).text()
    };
    ($key:literal, $($name:ident $(= $value:expr)?),+ $(,)?) => {
        const { $crate::Key::with_values($key, &[$(stringify!($name)),+]) }
            .format(&[$((stringify!($name), $crate::tr_value!($name $(= $value)?))),+])
    };
}

/// A text with plural forms: `tr_n!("search.matches", count)` picks the form for `count` and fills
/// in `{count}`. More placeholders follow as in [`tr!`].
#[macro_export]
macro_rules! tr_n {
    ($key:literal, $count:expr $(, $name:ident $(= $value:expr)?)* $(,)?) => {{
        let count = $count;
        const { $crate::Key::plural($key, &["count" $(, stringify!($name))*]) }.format_count(
            $crate::Count::to_count(&count),
            &[
                ("count", &count as &dyn ::std::fmt::Display)
                $(, (stringify!($name), $crate::tr_value!($name $(= $value)?)))*
            ],
        )
    }};
}

/// The [`Key`] of a text without placeholders, for constants and tables.
#[macro_export]
macro_rules! tr_key {
    ($key:literal) => {
        const { $crate::Key::plain($key) }
    };
}

/// A text whose placeholders another function fills in, such as shortcuts.
#[macro_export]
macro_rules! tr_template {
    ($key:literal) => {
        const { $crate::Key::template($key) }.text()
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! tr_value {
    ($name:ident) => {
        &$name as &dyn ::std::fmt::Display
    };
    ($name:ident = $value:expr) => {
        &$value as &dyn ::std::fmt::Display
    };
}

#[cfg(test)]
mod tests;
