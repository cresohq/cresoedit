#![expect(
    clippy::literal_string_with_formatting_args,
    reason = "snippet bodies use `${1:x}` syntax, not format strings"
)]
#![expect(
    clippy::single_range_in_vec_init,
    reason = "tab stops hold lists of byte ranges"
)]

use proptest::prelude::*;

use super::{ExpandOptions, ExpandedSnippet, IndentUnit, TabStop, expand_body};

const PLAIN: ExpandOptions<'static> = ExpandOptions {
    base_indent: "",
    indent: IndentUnit::Tab,
};

fn expand(body: &str) -> ExpandedSnippet {
    expand_body(body, PLAIN)
}

fn stop(index: u32, ranges: &[std::ops::Range<usize>]) -> TabStop {
    TabStop {
        index,
        ranges: ranges.to_vec(),
    }
}

fn selected(expanded: &ExpandedSnippet, index: u32) -> Vec<&str> {
    expanded
        .tab_stops
        .iter()
        .filter(|tab_stop| tab_stop.index == index)
        .flat_map(|tab_stop| tab_stop.ranges.iter())
        .filter_map(|range| expanded.text.get(range.clone()))
        .collect()
}

#[test]
fn plain_text_gets_implicit_final_stop() {
    let expanded = expand("hello");
    assert_eq!(expanded.text, "hello");
    assert_eq!(expanded.tab_stops, vec![stop(0, &[5..5])]);
}

#[test]
fn simple_tab_stops_are_ordered_with_final_last() {
    let expanded = expand("fn $2($1) {$0}");
    assert_eq!(expanded.text, "fn () {}");
    assert_eq!(
        expanded.tab_stops,
        vec![stop(1, &[4..4]), stop(2, &[3..3]), stop(0, &[7..7])]
    );
}

#[test]
fn braced_tab_stop_and_placeholder() {
    let expanded = expand("${1}let ${2:name} = ${3:value};");
    assert_eq!(expanded.text, "let name = value;");
    assert_eq!(selected(&expanded, 2), vec!["name"]);
    assert_eq!(selected(&expanded, 3), vec!["value"]);
    assert_eq!(selected(&expanded, 1), vec![""]);
}

#[test]
fn nested_placeholders() {
    let expanded = expand("${1:outer ${2:inner} end}");
    assert_eq!(expanded.text, "outer inner end");
    assert_eq!(selected(&expanded, 1), vec!["outer inner end"]);
    assert_eq!(selected(&expanded, 2), vec!["inner"]);
}

#[test]
fn mirrors_copy_the_first_default() {
    let expanded = expand("${1:id} = $1; $1");
    assert_eq!(expanded.text, "id = id; id");
    assert_eq!(
        expanded.tab_stops.first(),
        Some(&stop(1, &[0..2, 5..7, 9..11]))
    );
}

#[test]
fn mirror_before_default_still_copies_it() {
    let expanded = expand("$1 ${1:x}");
    assert_eq!(expanded.text, "x x");
    assert_eq!(selected(&expanded, 1), vec!["x", "x"]);
}

#[test]
fn mirrored_default_does_not_duplicate_inner_stops() {
    let expanded = expand("${1:a ${2:b}} $1");
    assert_eq!(expanded.text, "a b a b");
    assert_eq!(selected(&expanded, 2), vec!["b"]);
}

#[test]
fn self_referencing_mirror_terminates() {
    let expanded = expand("${1:a $1}");
    assert_eq!(expanded.text, "a a ");
    let cyclic = expand("${1:$2} ${2:$1}");
    assert!(cyclic.text.len() < 16, "text={:?}", cyclic.text);
}

#[test]
fn explicit_final_stop_is_used() {
    let expanded = expand("a$0b");
    assert_eq!(expanded.tab_stops, vec![stop(0, &[1..1])]);
    let placeholder = expand("${0:end}");
    assert_eq!(selected(&placeholder, 0), vec!["end"]);
}

#[test]
fn escapes_produce_literal_characters() {
    let expanded = expand(r"cost: \$1 \} \\ \n ${1:a\}b}");
    assert_eq!(expanded.text, r"cost: $1 } \ \n a}b");
    assert_eq!(selected(&expanded, 1), vec!["a}b"]);
}

#[test]
fn unmatched_close_brace_at_top_level_is_text() {
    assert_eq!(expand("a}b").text, "a}b");
}

#[test]
fn variables_and_malformed_syntax_stay_literal() {
    assert_eq!(expand("$TM_FILENAME").text, "$TM_FILENAME");
    assert_eq!(expand("${TM_FILENAME:x} $1").text, "${TM_FILENAME:x} ");
    assert_eq!(expand("${1:open").text, "${1:open");
    assert_eq!(expand("${x").text, "${x");
    assert_eq!(expand("$ ${ ${1x}").text, "$ ${ ${1x}");
    assert_eq!(expand("$99999999999").text, "$99999999999");
}

#[test]
fn choices_use_the_first_option() {
    let expanded = expand("${1|one,two|} ${2|a\\,b,c|}");
    assert_eq!(expanded.text, "one a,b");
    assert_eq!(selected(&expanded, 1), vec!["one"]);
    assert_eq!(expand("${1|open").text, "${1|open");
}

#[test]
fn multi_line_bodies_rebase_on_line_indent() {
    let options = ExpandOptions {
        base_indent: "    ",
        indent: IndentUnit::Spaces(2),
    };
    let expanded = expand_body("if ($1) {\n\t$0\n}", options);
    assert_eq!(expanded.text, "if () {\n      \n    }");
    assert_eq!(expanded.tab_stops.last(), Some(&stop(0, &[14..14])));
}

#[test]
fn only_leading_tabs_follow_indent_settings() {
    let options = ExpandOptions {
        base_indent: "\t",
        indent: IndentUnit::Spaces(4),
    };
    let expanded = expand_body("a\tb\n\t\tc\td\n \te", options);
    assert_eq!(expanded.text, "a\tb\n\t        c\td\n\t     e");
    let tabs = expand_body(
        "x\n\ty",
        ExpandOptions {
            base_indent: "  ",
            indent: IndentUnit::Tab,
        },
    );
    assert_eq!(tabs.text, "x\n  \ty");
}

#[test]
fn mirror_fan_out_is_bounded() {
    let mut body = String::new();
    for index in 1..=40 {
        let next = index + 1;
        for part in [
            "${",
            &index.to_string(),
            ":$",
            &next.to_string(),
            "$",
            &next.to_string(),
            "}",
        ] {
            body.push_str(part);
        }
    }
    let expanded = expand(&body);
    assert_eq!(expanded.tab_stops.len(), 42);
}

#[test]
fn repeated_unclosed_choices_stay_literal() {
    let body = "${1|".repeat(20_000) + "$2";
    let expanded = expand(&body);
    assert!(expanded.text.starts_with("${1|${1|"));
    assert_eq!(expanded.tab_stops.first().map(|stop| stop.index), Some(2));
}

#[test]
fn deep_nesting_does_not_overflow() {
    let body = "${1:".repeat(10_000) + &"}".repeat(10_000);
    let expanded = expand(&body);
    assert!(expanded.text.len() < body.len());
}

proptest! {
    #[test]
    fn plain_bodies_round_trip(body in "[^$\\\\}]*") {
        let expanded = expand(&body);
        prop_assert_eq!(&expanded.text, &body);
        prop_assert_eq!(expanded.tab_stops, vec![stop(0, &[body.len()..body.len()])]);
    }

    #[test]
    fn tab_stop_ranges_lie_inside_text(
        body in "([$\\\\{}:|,0-9a-z \n\t]|\\$\\{[0-9]:|\\$[0-9]){0,40}",
        spaces in 0_usize..5,
    ) {
        let expanded = expand_body(&body, ExpandOptions {
            base_indent: "  ",
            indent: IndentUnit::Spaces(spaces),
        });
        prop_assert_eq!(expanded.tab_stops.last().map(|tab_stop| tab_stop.index), Some(0));
        for tab_stop in &expanded.tab_stops {
            prop_assert!(!tab_stop.ranges.is_empty());
            for range in &tab_stop.ranges {
                prop_assert!(range.start <= range.end);
                prop_assert!(expanded.text.get(range.clone()).is_some());
            }
        }
    }
}
