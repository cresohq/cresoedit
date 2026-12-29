//! Chinese, Japanese, and Korean writing, where one character is a whole syllable or word.

/// Letters that one such character takes as long to say as, rounded up.
const LETTERS: usize = 4;

/// Whether `ch` is a Chinese, Japanese, or Korean letter.
pub(crate) const fn is_syllable(ch: char) -> bool {
    is_hangul(ch) || is_kana(ch) || is_han(ch)
}

pub(crate) const fn is_hangul(ch: char) -> bool {
    matches!(ch as u32, 0x1100..=0x11FF | 0x3131..=0x318E | 0xA960..=0xA97F | 0xAC00..=0xD7FF)
}

pub(crate) const fn is_kana(ch: char) -> bool {
    matches!(ch as u32, 0x3041..=0x3096 | 0x309D..=0x309F | 0x30A1..=0x30FA | 0x30FC..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F)
}

pub(crate) const fn is_han(ch: char) -> bool {
    matches!(ch as u32, 0x3005..=0x3007 | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF)
}

/// Whether `ch` is a mark of these scripts, such as `。` and `「`.
const fn is_mark(ch: char) -> bool {
    matches!(ch as u32, 0x3000..=0x303F | 0xFF00..=0xFF65)
}

/// Whether `text` has something written in these scripts.
pub(crate) fn has_syllables(text: &str) -> bool {
    text.chars().any(|ch| is_syllable(ch) || is_mark(ch))
}

/// How many letters `ch` takes as long to say as.
pub(crate) const fn weight(ch: char) -> usize {
    if is_syllable(ch) { LETTERS } else { 1 }
}

/// How long `text` is when it is spoken, in letters of a language such as English.
pub(crate) fn spoken_length(text: &str) -> usize {
    text.chars().map(weight).sum()
}

#[cfg(test)]
mod tests {
    use super::{has_syllables, spoken_length};

    #[test]
    fn a_syllable_counts_as_several_letters() {
        for (text, length) in [
            ("Grün, für", 9),
            ("Готово", 6),
            ("好的。", 9),
            ("はい、OK", 11),
            ("네.", 5),
        ] {
            assert_eq!(spoken_length(text), length, "{text}");
        }
        assert!(has_syllables("a。") && !has_syllables("«Да» – ça“"));
    }
}
