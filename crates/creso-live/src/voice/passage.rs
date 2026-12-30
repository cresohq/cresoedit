//! Sentences that are spoken in one go.
//!
//! The model chooses the pitch and the intonation anew for everything it is asked to say. Sentences
//! made one by one sound as if somebody else said each of them, short ones most of all.

use crate::script::{is_hangul, is_syllable, spoken_length};
use crate::speakable::{ends_wide, has_number};

/// [`spoken_length`] of a passage at most, about 40 seconds. Longer ones are steadier, but what
/// the user changes, such as the tempo, is only heard in the next one.
pub(super) const LONGEST: usize = 600;

/// One or more sentences.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Passage {
    pub(super) text: String,
    pub(super) sentences: usize,
}

impl Passage {
    pub(crate) fn new(sentence: &str) -> Self {
        Self {
            text: sentence.to_owned(),
            sentences: 1,
        }
    }

    /// Adds a sentence. Returns `false` when it does not fit any more.
    pub(crate) fn add(&mut self, sentence: &str) -> bool {
        // A request can only be stopped as a whole. Leave the sentence after a number
        // for its own request, even if the previous one had to be abandoned.
        if has_number(&self.text)
            || has_number(sentence)
            || spoken_length(&self.text) + 2 + spoken_length(sentence) > LONGEST
        {
            return false;
        }
        self.text.push_str(separator(&self.text, sentence));
        self.text.push_str(sentence);
        self.sentences += 1;
        true
    }
}

/// What goes between two sentences. Headings and list items often have no mark at their end, and
/// would run into the next one.
fn separator(before: &str, after: &str) -> &'static str {
    if ends_wide(before) {
        return "";
    }
    let end = before.trim_end_matches(['"', '\'', '”', '“', '«', '»', ')']);
    if end.ends_with(['.', '!', '?', '…', ':', ';', ',']) {
        " "
    } else if end.ends_with(|ch| is_syllable(ch) && !is_hangul(ch)) {
        "。"
    } else if after.starts_with(char::is_lowercase) || end.ends_with(is_hangul) {
        // Also the rest of a very long sentence that was cut.
        ", "
    } else {
        ". "
    }
}

#[cfg(test)]
mod tests {
    use super::{LONGEST, Passage};

    fn joined(sentences: &[&str]) -> String {
        let mut passage = Passage::new("");
        for (at, sentence) in sentences.iter().enumerate() {
            if at == 0 {
                passage = Passage::new(sentence);
            } else {
                assert!(passage.add(sentence));
            }
        }
        assert_eq!(passage.sentences, sentences.len());
        passage.text
    }

    #[test]
    fn every_sentence_has_an_end() {
        assert_eq!(joined(&["Alles grün.", "Fertig!"]), "Alles grün. Fertig!");
        assert_eq!(
            joined(&["Was neu ist", "Schneller", "auch leiser"]),
            "Was neu ist. Schneller, auch leiser"
        );
        assert_eq!(
            joined(&["So geht es:", "Er sagt „Ja.“", "Gut"]),
            "So geht es: Er sagt „Ja.“ Gut"
        );
        assert_eq!(
            joined(&["改动", "测试通过了。", "他说：“好。”", "完成"]),
            "改动。测试通过了。他说：“好。”完成"
        );
        assert_eq!(
            joined(&["요약", "테스트가 통과했습니다.", "끝"]),
            "요약, 테스트가 통과했습니다. 끝"
        );
    }

    #[test]
    fn a_passage_has_a_limit() {
        let sentence = "ä".repeat(LONGEST / 2 - 1);
        let mut passage = Passage::new(&sentence);
        assert!(passage.add(&sentence));
        let before = passage.clone();
        assert!(!passage.add("a"));
        assert_eq!(passage, before);
        // Fewer characters of a language that says more with each of them.
        let mut passage = Passage::new(&"测".repeat(LONGEST / 4 - 10));
        assert!(!passage.add("还有一个比较长的句子。"));
        // A single sentence is never refused.
        assert!(!Passage::new(&"a".repeat(LONGEST * 2)).add("b"));
    }
}
