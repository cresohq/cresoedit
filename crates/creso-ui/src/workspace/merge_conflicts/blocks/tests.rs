#![expect(
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "a missing block must fail the test"
)]

use std::rc::Rc;

use creso_core::merge_conflict::{TextChange, scan_conflicts};

use super::{Block, BlockKey, Blocks, Phase, Proposal};
use crate::inline_edit::view::Note;

const BLOCK: &str = "<<<<<<< a\n1\n=======\n2\n>>>>>>> b\n";

fn scanned(text: &str) -> Blocks {
    let mut blocks = Blocks::default();
    rescan(&mut blocks, text);
    blocks
}

fn rescan(blocks: &mut Blocks, text: &str) -> Vec<u64> {
    blocks.adopt(scan_conflicts(text), |range| {
        text.get(range).map(str::to_owned)
    })
}

fn keys(blocks: &Blocks) -> Vec<BlockKey> {
    blocks.iter().map(|block| block.key).collect()
}

fn starts(blocks: &Blocks) -> Vec<usize> {
    blocks
        .iter()
        .map(|block| block.conflict.range.start)
        .collect()
}

fn nth(blocks: &mut Blocks, index: usize) -> &mut Block {
    let key = keys(blocks)[index];
    blocks.get_mut(key).expect("block")
}

fn working(session: u64) -> Phase {
    Phase::Working {
        session,
        snapshot: Rc::from(BLOCK),
    }
}

fn proposal() -> Phase {
    Phase::Proposal(Rc::new(Proposal {
        snapshot: Rc::from(BLOCK),
        replacement: String::from("3\n"),
        added: Rc::from([]),
    }))
}

const fn insertion(at: usize, len: usize) -> TextChange {
    TextChange {
        start: at,
        old_end: at,
        new_end: at + len,
    }
}

#[test]
fn a_block_keeps_its_request_when_only_other_text_changes() {
    let mut blocks = scanned(&format!("{BLOCK}x\n{BLOCK}"));
    let before = keys(&blocks);
    nth(&mut blocks, 1).phase = working(7);
    assert_eq!(blocks.follow(insertion(0, 4)), Vec::<u64>::new());
    assert_eq!(starts(&blocks), [4, 4 + BLOCK.len() + 2]);
    let text = format!("new\n{BLOCK}x\n{BLOCK}");
    assert_eq!(rescan(&mut blocks, &text), Vec::<u64>::new());
    assert_eq!(keys(&blocks), before);
    assert_eq!(blocks.working_on(7).map(|block| block.key), Some(before[1]));
}

#[test]
fn an_edited_block_loses_its_request_or_proposal() {
    for (phase, stopped) in [(working(7), vec![7]), (proposal(), vec![])] {
        let mut blocks = scanned(BLOCK);
        nth(&mut blocks, 0).phase = phase;
        assert_eq!(blocks.follow(insertion(12, 1)), stopped);
        let block = nth(&mut blocks, 0);
        assert_eq!(block.phase, Phase::Open);
        assert!(block.note.as_ref().is_some_and(|note| note.error));
    }
}

#[test]
fn a_scan_finds_an_edit_that_was_not_reported() {
    let mut blocks = scanned(BLOCK);
    nth(&mut blocks, 0).phase = working(7);
    assert_eq!(rescan(&mut blocks, &BLOCK.replace('1', "one")), [7]);
    assert_eq!(nth(&mut blocks, 0).phase, Phase::Open);
}

#[test]
fn a_block_that_is_gone_stops_its_request() {
    let mut blocks = scanned(&format!("{BLOCK}{BLOCK}"));
    let second = keys(&blocks)[1];
    nth(&mut blocks, 0).phase = working(7);
    nth(&mut blocks, 1).phase = working(8);
    let whole = TextChange {
        start: 0,
        old_end: BLOCK.len(),
        new_end: 2,
    };
    assert_eq!(blocks.follow(whole), [7]);
    assert_eq!((keys(&blocks), starts(&blocks)), (vec![second], vec![2]));
    // The closing marker of the other one was removed.
    assert_eq!(rescan(&mut blocks, "1\n<<<<<<< a\n1\n=======\n2\n"), [8]);
    assert!(blocks.is_empty() && blocks.damaged);
}

#[test]
fn undo_brings_a_block_back_as_a_new_one() {
    let text = format!("{BLOCK}x\n{BLOCK}");
    let mut blocks = scanned(&text);
    let first = keys(&blocks)[0];
    assert!(blocks.remove(first).is_some());
    let whole = TextChange {
        start: 0,
        old_end: BLOCK.len(),
        new_end: 2,
    };
    blocks.follow(whole);
    let undone = TextChange {
        start: 0,
        old_end: 2,
        new_end: BLOCK.len(),
    };
    blocks.follow(undone);
    rescan(&mut blocks, &text);
    assert_eq!(starts(&blocks), [0, BLOCK.len() + 2]);
    assert!(blocks.get(first).is_none());
}

#[test]
fn the_cursor_finds_its_block_and_the_neighbors() {
    let len = BLOCK.len();
    let blocks = scanned(&format!("x\n{BLOCK}y\n{BLOCK}"));
    let (first, second) = (keys(&blocks)[0], keys(&blocks)[1]);
    let key = |block: Option<&Block>| block.map(|block| block.key);
    assert_eq!(key(blocks.at(0)), None);
    assert_eq!(key(blocks.at(2)), Some(first));
    assert_eq!(key(blocks.at(2 + len)), None);
    // The end of the file still belongs to a block that ends it.
    assert_eq!(key(blocks.at(4 + 2 * len)), Some(second));

    assert_eq!(key(blocks.next(0)), Some(first));
    assert_eq!(key(blocks.next(2)), Some(second));
    assert_eq!(key(blocks.next(4 + len)), Some(first));
    assert_eq!(key(blocks.previous(4 + len + 5)), Some(first));
    assert_eq!(key(blocks.previous(3 + len)), Some(first));
    assert_eq!(key(blocks.previous(5)), Some(second));
    assert_eq!(key(Blocks::default().next(0)), None);
}

#[test]
fn only_a_few_requests_run_at_once() {
    let mut blocks = scanned(&BLOCK.repeat(5));
    let all = keys(&blocks);
    nth(&mut blocks, 0).phase = proposal();
    assert!(blocks.queue_open());
    assert!(!blocks.queue_open());
    for (index, session) in [(1, 1), (2, 2), (3, 3)] {
        assert_eq!(blocks.next_to_start(), Some(all[index]));
        nth(&mut blocks, index).phase = working(session);
    }
    assert_eq!(blocks.next_to_start(), None);
    assert_eq!(blocks.sessions().collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!(nth(&mut blocks, 2).reopen(Some(Note::info("x"))), Some(2));
    assert_eq!(blocks.next_to_start(), Some(all[4]));
}
