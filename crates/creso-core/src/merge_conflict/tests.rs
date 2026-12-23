#![expect(
    clippy::string_slice,
    reason = "test texts are ASCII and the ranges come from the scan"
)]

use proptest::prelude::*;

use super::{
    ConflictChoice, TextChange, fit_replacement, has_conflict_marker, resolve_conflict,
    scan_conflicts, whole_conflict,
};

const TWO_WAY: &str = "a\n<<<<<<< HEAD\nx\n=======\ny\nz\n>>>>>>> topic/one\nb\n";

fn parts(text: &str) -> Vec<(&str, Option<&str>, &str)> {
    scan_conflicts(text)
        .blocks
        .iter()
        .map(|block| {
            (
                &text[block.current.clone()],
                block.base.clone().map(|base| &text[base]),
                &text[block.incoming.clone()],
            )
        })
        .collect()
}

#[test]
fn a_two_way_block_has_its_sides_and_labels() {
    let scan = scan_conflicts(TWO_WAY);
    assert_eq!(parts(TWO_WAY), [("x\n", None, "y\nz\n")]);
    assert!(!scan.damaged && !scan.is_resolved());
    let labels = scan.blocks.first().map(|block| block.labels.clone());
    assert_eq!(
        labels.map(|labels| (labels.current, labels.incoming)),
        Some((String::from("HEAD"), String::from("topic/one")))
    );
}

#[test]
fn a_diff3_block_has_a_base_that_no_choice_keeps() {
    let text = "<<<<<<< ours\nx\n||||||| 1a2b3c\nold\n=======\ny\n>>>>>>> theirs\n";
    assert_eq!(parts(text), [("x\n", Some("old\n"), "y\n")]);
    let both = resolve_conflict(text, ConflictChoice::Both);
    assert_eq!(both.as_deref(), Some("x\ny\n"));
    let block = whole_conflict(text);
    assert_eq!(block.map(|block| block.labels.base), Some("1a2b3c".into()));
}

#[test]
fn nested_markers_of_a_merge_base_are_text() {
    let text = "<<<<<<< a\nx\n||||||| base\n<<<<<<<<< b\n1\n=========\n2\n>>>>>>>>> c\n=======\ny\n\
                >>>>>>> d\n";
    let base = "<<<<<<<<< b\n1\n=========\n2\n>>>>>>>>> c\n";
    assert_eq!(parts(text), [("x\n", Some(base), "y\n")]);
}

#[test]
fn crlf_lines_keep_their_breaks() {
    let text = "<<<<<<< HEAD\r\nx\r\n=======\r\ny\r\n>>>>>>> t\r\n";
    assert_eq!(parts(text), [("x\r\n", None, "y\r\n")]);
    let labels = whole_conflict(text).map(|block| block.labels);
    assert_eq!(labels.map(|labels| labels.incoming), Some("t".into()));
    let both = resolve_conflict(text, ConflictChoice::Both);
    assert_eq!(both.as_deref(), Some("x\r\ny\r\n"));
}

#[test]
fn a_block_at_the_end_without_a_line_break_leaves_none() {
    for (text, kept) in [
        ("<<<<<<< a\nx\n=======\ny\n>>>>>>> b", "y"),
        ("<<<<<<< a\r\nx\r\n=======\r\ny\r\n>>>>>>> b", "y"),
    ] {
        let incoming = resolve_conflict(text, ConflictChoice::Incoming);
        assert_eq!(incoming.as_deref(), Some(kept));
    }
}

#[test]
fn empty_sides_resolve_to_nothing() {
    let text = "<<<<<<< a\n=======\ny\n>>>>>>> b\n";
    assert_eq!(parts(text), [("", None, "y\n")]);
    let current = resolve_conflict(text, ConflictChoice::Current);
    assert_eq!(current.as_deref(), Some(""));
    assert_eq!(parts("<<<<<<<\n=======\n>>>>>>>\n"), [("", None, "")]);
}

#[test]
fn several_blocks_are_found_in_order() {
    let text = format!("{TWO_WAY}{TWO_WAY}");
    let starts: Vec<usize> = scan_conflicts(&text)
        .blocks
        .iter()
        .map(|block| block.range.start)
        .collect();
    assert_eq!(starts, [2, TWO_WAY.len() + 2]);
}

#[test]
fn incomplete_and_repeated_markers_give_no_block() {
    for text in [
        "<<<<<<< a\nx\n",
        "<<<<<<< a\nx\n=======\ny\n",
        "<<<<<<< a\nx\n>>>>>>> b\n",
        "x\n=======\ny\n>>>>>>> b\n",
        "||||||| base\n",
        "<<<<<<< a\nx\n=======\ny\n=======\nz\n>>>>>>> b\n",
        "<<<<<<< a\nx\n=======\ny\n||||||| c\nz\n>>>>>>> b\n",
    ] {
        let scan = scan_conflicts(text);
        assert!(scan.blocks.is_empty() && scan.damaged, "{text}");
        assert!(!scan.is_resolved(), "{text}");
    }
}

#[test]
fn an_incomplete_block_does_not_hide_its_complete_neighbors() {
    let text = format!("{TWO_WAY}<<<<<<< a\nx\n{TWO_WAY}");
    let scan = scan_conflicts(&text);
    assert_eq!(scan.blocks.len(), 2);
    assert!(scan.damaged);
    let text = format!("x\n=======\ny\n>>>>>>> b\n{TWO_WAY}");
    assert_eq!(scan_conflicts(&text).blocks.len(), 1);
}

#[test]
fn nested_blocks_give_no_block() {
    let inner = "<<<<<<< b\n1\n=======\n2\n>>>>>>> b\n";
    let nested = format!("<<<<<<< a\n{inner}=======\nw\n>>>>>>> a\n");
    let text = format!("{TWO_WAY}{nested}{TWO_WAY}");
    let scan = scan_conflicts(&text);
    let starts: Vec<usize> = scan.blocks.iter().map(|block| block.range.start).collect();
    assert_eq!(starts, [2, TWO_WAY.len() + nested.len() + 2]);
    assert!(scan.damaged);
}

#[test]
fn similar_lines_are_text() {
    for text in [
        "Title\n=======\ntext\n",
        "<<<<<<<< a\n",
        " <<<<<<< a\n",
        "<<<<<<<a\n",
        "ü\n",
        "<<<<<<ü\n",
        "",
    ] {
        assert!(scan_conflicts(text).is_resolved(), "{text}");
    }
    assert!(has_conflict_marker("a\n======="));
    assert!(!has_conflict_marker("a\n====== =\n"));
}

#[test]
fn only_exactly_one_whole_block_resolves() {
    assert_eq!(resolve_conflict(TWO_WAY, ConflictChoice::Current), None);
    let block = "<<<<<<< a\nx\n=======\ny\n>>>>>>> b\n";
    let twice = block.repeat(2);
    assert_eq!(resolve_conflict(&twice, ConflictChoice::Current), None);
    let current = resolve_conflict(block, ConflictChoice::Current);
    assert_eq!(current.as_deref(), Some("x\n"));
}

#[test]
fn a_replacement_takes_the_line_breaks_of_its_block() {
    let lf = "<<<<<<< a\n=======\n>>>>>>> b\n";
    assert_eq!(fit_replacement("x\ny", lf), "x\ny\n");
    assert_eq!(fit_replacement("x\n\n", lf), "x\n\n");
    assert_eq!(fit_replacement("", lf), "");
    assert_eq!(fit_replacement("x\r\ny\n", lf), "x\ny\n");
    let crlf = "<<<<<<< a\r\n=======\r\n>>>>>>> b\r\n";
    assert_eq!(fit_replacement("x\ny", crlf), "x\r\ny\r\n");
    assert_eq!(fit_replacement("x\n", lf.trim_end()), "x");
}

#[test]
fn a_block_follows_edits_around_it() {
    let change = |start, old_end, new_end| TextChange {
        start,
        old_end,
        new_end,
    };
    let block = scan_conflicts(TWO_WAY).blocks.remove(0);

    let mut moved = block.clone();
    assert!(moved.follow(change(0, 0, 5)));
    assert_eq!(moved.range, block.range.start + 5..block.range.end + 5);
    assert_eq!(moved.incoming.start, block.incoming.start + 5);

    let mut kept = block.clone();
    assert!(kept.follow(change(
        block.range.end,
        block.range.end + 1,
        block.range.end
    )));
    assert_eq!(kept, block);

    let mut grown = block.clone();
    let inside = block.current.start;
    assert!(grown.follow(change(inside, inside, inside + 3)));
    assert_eq!(grown.range.end, block.range.end + 3);
    assert_eq!(grown.incoming.start, block.incoming.start + 3);

    let mut replaced = block.clone();
    assert!(!replaced.follow(change(
        block.range.start,
        block.range.end,
        block.range.start
    )));
}

/// Ordinary lines, lone markers, and complete blocks in any order.
fn any_text() -> impl Strategy<Value = String> {
    let words = || prop::collection::vec("[a-zü ]{0,6}", 0..3);
    let block =
        (words(), prop::option::of(words()), words()).prop_map(|(current, base, incoming)| {
            let mut lines = vec![String::from("<<<<<<< a")];
            lines.extend(current);
            if let Some(base) = base {
                lines.push(String::from("||||||| b"));
                lines.extend(base);
            }
            lines.push(String::from("======="));
            lines.extend(incoming);
            lines.push(String::from(">>>>>>> c"));
            lines
        });
    let marker = prop_oneof![
        Just("<<<<<<< a"),
        Just("||||||| b"),
        Just("======="),
        Just(">>>>>>> c")
    ]
    .prop_map(|line| vec![line.to_owned()]);
    let segments = prop::collection::vec(prop_oneof![4 => words(), 4 => block, 1 => marker], 1..8);
    (segments, any::<bool>(), any::<bool>()).prop_map(|(segments, crlf, cut)| {
        let ending = if crlf { "\r\n" } else { "\n" };
        let lines: Vec<String> = segments.into_iter().flatten().collect();
        let text = lines.join(ending);
        if cut || text.is_empty() {
            text
        } else {
            text + ending
        }
    })
}

proptest! {
    #[test]
    fn blocks_are_whole_ordered_and_resolve_on_their_own(text in any_text()) {
        let scan = scan_conflicts(&text);
        let mut end = 0;
        for block in &scan.blocks {
            prop_assert!(block.range.start >= end);
            end = block.range.end;
            let own = text.get(block.range.clone()).unwrap_or_default();
            prop_assert!(whole_conflict(own).is_some());
        }
    }

    #[test]
    fn resolving_one_block_leaves_all_text_outside_it(
        text in any_text(),
        pick in any::<prop::sample::Index>(),
        choice in prop_oneof![
            Just(ConflictChoice::Current),
            Just(ConflictChoice::Incoming),
            Just(ConflictChoice::Both),
        ],
    ) {
        let blocks = scan_conflicts(&text).blocks;
        prop_assume!(!blocks.is_empty());
        let index = pick.index(blocks.len());
        let Some(block) = blocks.get(index) else {
            return Ok(());
        };
        let own = text.get(block.range.clone()).unwrap_or_default();
        let kept = resolve_conflict(own, choice).unwrap_or_default();
        let mut resolved = text.clone();
        resolved.replace_range(block.range.clone(), &kept);

        prop_assert_eq!(resolved.get(..block.range.start), text.get(..block.range.start));
        prop_assert_eq!(
            resolved.get(block.range.start + kept.len()..),
            text.get(block.range.end..)
        );

        // The other blocks are the same blocks, moved by the change.
        let change = TextChange {
            start: block.range.start,
            old_end: block.range.end,
            new_end: block.range.start + kept.len(),
        };
        let mut others = blocks.clone();
        others.remove(index);
        for other in &mut others {
            prop_assert!(other.follow(change));
        }
        prop_assert_eq!(scan_conflicts(&resolved).blocks, others);
    }
}
