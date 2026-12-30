//! Write out numbers just before synthesis, once the language of the reply is known.

use std::borrow::Cow;

use crate::phrases::Language;

#[cfg(test)]
mod tests;

struct Words {
    german: bool,
    small: [&'static str; 20],
    tens: [&'static str; 8],
}

const ENGLISH: Words = Words {
    german: false,
    small: [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ],
    tens: [
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ],
};

const GERMAN: Words = Words {
    german: true,
    small: [
        "null",
        "eins",
        "zwei",
        "drei",
        "vier",
        "fünf",
        "sechs",
        "sieben",
        "acht",
        "neun",
        "zehn",
        "elf",
        "zwölf",
        "dreizehn",
        "vierzehn",
        "fünfzehn",
        "sechzehn",
        "siebzehn",
        "achtzehn",
        "neunzehn",
    ],
    tens: [
        "zwanzig", "dreißig", "vierzig", "fünfzig", "sechzig", "siebzig", "achtzig", "neunzig",
    ],
};

pub(super) fn rewrite(text: &str, language: Option<Language>) -> Cow<'_, str> {
    let words = match language {
        Some(Language::English) => &ENGLISH,
        Some(Language::German) => &GERMAN,
        _ => return Cow::Borrowed(text),
    };
    let mut rest = text;
    let mut out = String::new();
    while let Some(start) = rest.find(digit) {
        let (before, number) = rest.split_at(start);
        let (digits, after) = split_digits(number);
        if let Some((spoken, tail)) = words.repeated(digits, after) {
            words.before_number(&mut out, before, after);
            out.push_str(&spoken);
            rest = tail;
        } else if let Some(prefix) = before.strip_suffix(['.', ','])
            && !prefix.ends_with(char::is_alphanumeric)
        {
            words.before_number(&mut out, prefix, "");
            out.push_str(match (before.ends_with('.'), words.german) {
                (true, true) => "Punkt ",
                (true, false) => "point ",
                (false, true) => "Komma ",
                (false, false) => "comma ",
            });
            words.spell(&mut out, digits);
            rest = after;
        } else {
            words.before_number(&mut out, before, after);
            words.write_digits(&mut out, digits);
            rest = after;
        }
        // Between digits read punctuation literally. Guessing whether 1.234 is a decimal,
        // a version or a grouped integer could change the value by three orders of magnitude.
        while let Some((separator, tail)) = words.separator(rest) {
            out.push(' ');
            out.push_str(separator);
            out.push(' ');
            let (part, after) = split_digits(tail);
            words.spell(&mut out, part);
            rest = after;
        }
        if rest.starts_with(char::is_alphabetic) {
            out.push(' ');
        }
    }
    if out.is_empty() {
        return Cow::Borrowed(text);
    }
    out.push_str(rest);
    Cow::Owned(out)
}

const fn digit(ch: char) -> bool {
    ch.is_ascii_digit()
}

fn split_digits(text: &str) -> (&str, &str) {
    text.split_at(text.bytes().take_while(u8::is_ascii_digit).count())
}

impl Words {
    /// Even with the digits written out, the voice sometimes adds another zero to 0.0.0.0.
    /// Only count a complete sequence of identical single digits.
    fn repeated<'a>(&self, first: &str, mut tail: &'a str) -> Option<(String, &'a str)> {
        if first.len() != 1 {
            return None;
        }
        let mut count = 1;
        while let Some(next) = tail
            .strip_prefix('.')
            .filter(|text| text.starts_with(digit))
        {
            let (part, rest) = split_digits(next);
            if part != first {
                return None;
            }
            count += 1;
            tail = rest;
        }
        if count < 4 {
            return None;
        }
        let times = self.cardinal(count)?;
        let word = self.small.get(first.parse::<usize>().ok()?)?;
        let spoken = if self.german {
            format!("{times}mal {word}, jeweils durch einen Punkt getrennt")
        } else {
            let plural = if *word == "six" { "es" } else { "s" };
            format!("{times} {word}{plural} separated by dots")
        };
        Some((spoken, tail))
    }

    fn before_number(&self, out: &mut String, before: &str, after: &str) {
        if let Some(prefix) = before.strip_suffix(['v', 'V'])
            && !prefix.ends_with(char::is_alphanumeric)
            && after
                .strip_prefix('.')
                .is_some_and(|tail| tail.starts_with(digit))
        {
            out.push_str(prefix);
            out.push_str(if self.german { "Version " } else { "version " });
        } else if let Some(prefix) = before.strip_suffix(['-', '−', '+'])
            && !prefix.ends_with(char::is_alphanumeric)
        {
            out.push_str(prefix);
            out.push_str(if before.ends_with('+') {
                "plus "
            } else {
                "minus "
            });
        } else {
            out.push_str(before);
            if before.ends_with(char::is_alphabetic) {
                out.push(' ');
            }
        }
    }

    fn separator<'a>(&self, text: &'a str) -> Option<(&'static str, &'a str)> {
        let mut chars = text.chars();
        let separator = match (chars.next()?, self.german) {
            ('.', true) => "Punkt",
            ('.', false) => "point",
            (',', true) => "Komma",
            (',', false) => "comma",
            (':', true) => "Doppelpunkt",
            (':', false) => "colon",
            ('/', true) => "Schrägstrich",
            ('/', false) => "slash",
            ('-', true) => "Strich",
            ('-', false) => "dash",
            ('–', true) => "bis",
            ('–', false) => "to",
            _ => return None,
        };
        let tail = chars.as_str();
        tail.starts_with(digit).then_some((separator, tail))
    }

    fn write_digits(&self, out: &mut String, digits: &str) {
        if digits.len() <= 7
            && !digits.starts_with('0')
            && let Ok(value) = digits.parse()
            && let Some(number) = self.cardinal(value)
        {
            out.push_str(&number);
        } else {
            self.spell(out, digits);
        }
    }

    fn spell(&self, out: &mut String, digits: &str) {
        for (index, byte) in digits.bytes().enumerate() {
            if index != 0 {
                out.push(' ');
            }
            if let Some(word) = self.small.get(usize::from(byte - b'0')) {
                out.push_str(word);
            } else {
                out.push(char::from(byte));
            }
        }
    }

    fn prefix(&self, n: usize) -> Option<String> {
        let mut word = self.cardinal(n)?;
        // eins becomes ein in compounds, also in einhunderteintausend.
        if self.german && word.ends_with("eins") {
            word.pop();
        }
        Some(word)
    }

    /// Only plain integers. Never parse fractions as numbers or round through a float.
    fn cardinal(&self, n: usize) -> Option<String> {
        if let Some(word) = self.small.get(n) {
            return Some((*word).to_owned());
        }
        if n < 100 {
            let tens = self.tens.get(n / 10 - 2)?;
            return Some(if n.is_multiple_of(10) {
                (*tens).to_owned()
            } else if self.german {
                format!("{}und{tens}", self.prefix(n % 10)?)
            } else {
                format!("{tens}-{}", self.cardinal(n % 10)?)
            });
        }
        let (scale, english, german) = match n {
            ..1000 => (100, " hundred", "hundert"),
            1000..1_000_000 => (1000, " thousand", "tausend"),
            1_000_000 => {
                return Some(
                    if self.german {
                        "eine Million"
                    } else {
                        "one million"
                    }
                    .to_owned(),
                );
            }
            _ => return None,
        };
        let mut number = self.prefix(n / scale)?;
        number.push_str(if self.german { german } else { english });
        if !n.is_multiple_of(scale) {
            if !self.german {
                number.push(' ');
            }
            number.push_str(&self.cardinal(n % scale)?);
        }
        Some(number)
    }
}
