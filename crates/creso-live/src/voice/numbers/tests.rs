use std::borrow::Cow;

use super::{Language, rewrite};
use proptest::prelude::*;

#[test]
fn numbers_in_replies() {
    for (text, german, english) in [
        (
            "-.50 (.05) −,05",
            "minus Punkt fünf null (Punkt null fünf) minus Komma null fünf",
            "minus point five zero (point zero five) minus comma zero five",
        ),
        (
            "5.0.0, v4.5.0.",
            "fünf Punkt null Punkt null, Version vier Punkt fünf Punkt null.",
            "five point zero point zero, version four point five point zero.",
        ),
        (
            "0.0.0.0",
            "viermal null, jeweils durch einen Punkt getrennt",
            "four zeros separated by dots",
        ),
        (
            "6.6.6.6.6.",
            "fünfmal sechs, jeweils durch einen Punkt getrennt.",
            "five sixes separated by dots.",
        ),
        (
            "0.0.0.01",
            "null Punkt null Punkt null Punkt null eins",
            "zero point zero point zero point zero one",
        ),
        (
            "127.0.0.1",
            "einhundertsiebenundzwanzig Punkt null Punkt null Punkt eins",
            "one hundred twenty-seven point zero point zero point one",
        ),
        (
            "1,234.50 MB",
            "eins Komma zwei drei vier Punkt fünf null MB",
            "one comma two three four point five zero MB",
        ),
        (
            "1.234,50MB",
            "eins Punkt zwei drei vier Komma fünf null MB",
            "one point two three four comma five zero MB",
        ),
        (
            "-3,05, +4.0",
            "minus drei Komma null fünf, plus vier Punkt null",
            "minus three comma zero five, plus four point zero",
        ),
        (
            "31.12.26",
            "einunddreißig Punkt eins zwei Punkt zwei sechs",
            "thirty-one point one two point two six",
        ),
        (
            "12/31/26",
            "zwölf Schrägstrich drei eins Schrägstrich zwei sechs",
            "twelve slash three one slash two six",
        ),
        (
            "09:02",
            "null neun Doppelpunkt null zwei",
            "zero nine colon zero two",
        ),
        (
            "2–3, 5-7",
            "zwei bis drei, fünf Strich sieben",
            "two to three, five dash seven",
        ),
        (
            "101021",
            "einhunderteintausendeinundzwanzig",
            "one hundred one thousand twenty-one",
        ),
        ("1000000", "eine Million", "one million"),
        (".50", "Punkt fünf null", "point five zero"),
        (
            "für 002.005!",
            "für null null zwei Punkt null null fünf!",
            "für zero zero two point zero zero five!",
        ),
    ] {
        assert_eq!(rewrite(text, Some(Language::German)), german, "{text}");
        assert_eq!(rewrite(text, Some(Language::English)), english, "{text}");
    }
}

#[test]
fn other_languages_and_text_without_numbers_are_untouched() {
    for language in [None, Some(Language::Japanese), Some(Language::French)] {
        assert_eq!(rewrite("v5.0.0", language), "v5.0.0");
    }
    assert!(matches!(
        rewrite("Hello.", Some(Language::English)),
        Cow::Borrowed(_)
    ));
}

proptest! {
    #[test]
    fn even_very_long_fractions_keep_every_digit(fraction in "[0-9]{1,120}") {
        let text = format!("0.{fraction}");
        let words = rewrite(&text, Some(Language::English));
        let digits = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];
        let restored: String = words.split_whitespace().skip(2).filter_map(|word| {
            digits.iter().position(|&digit| word == digit).map(|pos| pos.to_string())
        }).collect();
        prop_assert_eq!(restored, fraction);
    }
}
