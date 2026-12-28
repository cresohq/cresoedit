//! Tests of the patch in `kit/creso-kit-base` (`text/offscreen_blocks.rs`) that lays out only the
//! blocks in view of a long answer.
//!
//! Every test plays the same steps in a view that skips the blocks out of view and in one that
//! draws all of them, and expects the same heights, positions, and copied text from both.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use creso_kit::base::{TextSelection, Theme};
use creso_kit::component::text::{TextView, TextViewState};
use creso_kit::{
    AppContext as _, Bounds, Context, Entity, FollowMode, InteractiveElement as _, IntoElement,
    ListAlignment, ListState, Modifiers, MouseButton, ParentElement as _, Pixels, Point, Render,
    ScrollDelta, ScrollEvent, Styled as _, TestAppContext, VisualTestContext, Window, div, list,
    point, px,
};

const VIEWPORT: f32 = 300.0;
/// Sections of an answer, each with one code block.
const SECTIONS: usize = 40;

/// A chat with a short question above the answer that is written.
struct Chat {
    list: ListState,
    question: Entity<TextViewState>,
    answer: Entity<TextViewState>,
    skip: bool,
    width: Pixels,
    code_blocks_built: Arc<AtomicUsize>,
}

impl Render for Chat {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        let (question, answer) = (self.question.clone(), self.answer.clone());
        let skip = self.skip;
        let built = self.code_blocks_built.clone();
        div().w(self.width).h(px(VIEWPORT)).child(
            list(self.list.clone(), move |index, _, _| {
                if index == 0 {
                    let question = TextView::new(&question).selectable(true);
                    return div().h(px(50.0)).child(question).into_any_element();
                }
                let built = built.clone();
                let body = TextView::new(&answer)
                    .selectable(true)
                    .skip_offscreen_blocks(skip)
                    .code_block_actions(move |code, _, _| {
                        built.fetch_add(1, Ordering::Relaxed);
                        let name = code.code().trim().to_owned();
                        div()
                            .id("action")
                            .size(px(10.0))
                            .tab_index(0)
                            .debug_selector(move || name)
                    });
                div().px_2().pb_3().child(body).into_any_element()
            })
            .size_full(),
        )
    }
}

fn section(index: usize) -> String {
    format!(
        "## Part {index}\n\nA paragraph with `code`, **bold** text, and enough words to wrap over \
         a few lines of the narrow list.\n\n```rust\ncode_{index}\n```\n\n- one\n- two with a \
         longer text that wraps as well, as list items do\n\n| a | b |\n|---|---|\n| 1 | \
         {index} |\n\n> A quote.\n\n"
    )
}

struct Fixture {
    cx: VisualTestContext,
    chat: Entity<Chat>,
    code_blocks_built: Arc<AtomicUsize>,
    text: String,
}

/// What both ways of drawing have to agree on.
#[derive(Debug, PartialEq)]
struct Shown {
    answer: Option<Bounds<Pixels>>,
    code_blocks: Vec<(usize, Bounds<Pixels>)>,
}

impl Fixture {
    fn open(skip: bool, cx: &mut TestAppContext) -> Self {
        let code_blocks_built = Arc::new(AtomicUsize::new(0));
        let made = Rc::new(RefCell::new(None));
        let (cx, _) = super::open(
            {
                let (built, made) = (code_blocks_built.clone(), made.clone());
                move |cx| {
                    let list = ListState::new(2, ListAlignment::Top, px(100.0));
                    list.set_follow_mode(FollowMode::Tail);
                    let question = cx.new(|cx| TextViewState::markdown("A question", cx));
                    let answer = cx.new(|cx| TextViewState::markdown("", cx));
                    let chat = cx.new(|_| Chat {
                        list,
                        question,
                        answer,
                        skip,
                        width: px(400.0),
                        code_blocks_built: built,
                    });
                    *made.borrow_mut() = Some(chat.clone());
                    vec![chat.into()]
                }
            },
            cx,
        );
        cx.run_until_parked();
        let Some(chat) = made.borrow_mut().take() else {
            panic!("the chat was not made");
        };
        Self {
            cx,
            chat,
            code_blocks_built,
            text: String::new(),
        }
    }

    /// Writes `text` in small pieces, drawing after each, as an answer streams in.
    fn stream(&mut self, text: &str) {
        let words: Vec<&str> = text.split_inclusive(' ').collect();
        for piece in words.chunks(4) {
            self.text.push_str(&piece.concat());
            let text = self.text.clone();
            self.chat.update(&mut self.cx, |chat, cx| {
                chat.answer
                    .update(cx, |answer, cx| answer.set_text(&text, cx));
                cx.notify();
            });
            self.cx.run_until_parked();
        }
    }

    /// Draws a frame and counts the code blocks it built.
    fn built_in_next_frame(&mut self) -> usize {
        self.code_blocks_built.store(0, Ordering::Relaxed);
        self.chat.update(&mut self.cx, |_, cx| cx.notify());
        self.cx.run_until_parked();
        self.code_blocks_built.load(Ordering::Relaxed)
    }

    fn scroll(&mut self, pixels: f32) {
        self.cx.simulate_event(ScrollEvent {
            position: point(px(200.0), px(VIEWPORT / 2.0)),
            delta: ScrollDelta::Pixels(point(px(0.0), px(pixels))),
            ..ScrollEvent::default()
        });
        self.cx.run_until_parked();
    }

    fn shown(&mut self) -> Shown {
        let answer = (self.chat).read_with(&self.cx, |chat, _| chat.list.bounds_for_item(1));
        let code_blocks = (0..SECTIONS)
            .filter_map(|index| {
                let name: &'static str = Box::leak(format!("code_{index}").into_boxed_str());
                let bounds = self.cx.debug_bounds(name)?;
                let in_view = bounds.bottom() > px(0.0) && bounds.top() < px(VIEWPORT);
                in_view.then_some((index, bounds))
            })
            .collect();
        Shown {
            answer,
            code_blocks,
        }
    }

    fn draw(&mut self) {
        self.cx.run_until_parked();
        self.cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
    }

    fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) -> String {
        let modifiers = Modifiers::default();
        // Each step is drawn before the next one: a selection starts on the text of the last frame.
        self.cx
            .simulate_mouse_down(from, MouseButton::Left, modifiers);
        self.draw();
        self.cx
            .simulate_mouse_move(to, Some(MouseButton::Left), modifiers);
        self.draw();
        self.cx.simulate_mouse_up(to, MouseButton::Left, modifiers);
        self.draw();
        self.cx.update(TextSelection::selected_text)
    }
}

fn answer() -> String {
    (0..SECTIONS).map(section).collect()
}

/// Runs `steps` in both ways of drawing and expects the same result.
fn same_in_both<T: std::fmt::Debug + PartialEq>(
    cx: &mut TestAppContext,
    steps: impl Fn(&mut Fixture) -> T,
) -> T {
    let expected = steps(&mut Fixture::open(false, cx));
    let skipping = steps(&mut Fixture::open(true, cx));
    assert_eq!(skipping, expected);
    skipping
}

#[creso_kit::test]
fn a_streamed_answer_lays_out_only_the_blocks_in_view(cx: &mut TestAppContext) {
    let built = Cell::new(0);
    let shown = same_in_both(cx, |chat| {
        chat.stream(&answer());
        built.set(chat.built_in_next_frame());
        chat.shown()
    });
    assert!(!shown.code_blocks.is_empty(), "code blocks are in view");
    assert!(
        shown
            .answer
            .is_some_and(|bounds| bounds.size.height > px(20.0 * VIEWPORT)),
        "the answer is much taller than the list: {shown:?}"
    );
    assert!(
        built.get() <= 2 * shown.code_blocks.len() + 2,
        "{} code blocks were built",
        built.get()
    );
}

#[creso_kit::test]
fn scrolling_shows_the_blocks_that_were_out_of_view(cx: &mut TestAppContext) {
    let shown = same_in_both(cx, |chat| {
        chat.stream(&answer());
        [40.0, 700.0, 2600.0, -900.0].map(|pixels| {
            chat.scroll(pixels);
            chat.shown()
        })
    });
    for shown in shown {
        assert!(!shown.code_blocks.is_empty(), "code blocks are in view");
    }
}

/// After two frames of steady scrolling a list may move a layer that holds its rows instead of
/// drawing them. It must not hold a row without the blocks that come into view later.
#[creso_kit::test]
fn slow_scrolling_shows_every_block_that_comes_into_view(cx: &mut TestAppContext) {
    let steps = same_in_both(cx, |chat| {
        chat.stream(&answer());
        [12.0; 80].map(|pixels| {
            chat.scroll(pixels);
            // A block missing from the frame would leave out its quads.
            let quads = chat.cx.update(|window, _| window.painted_quads().len());
            (chat.shown().answer, quads)
        })
    });
    assert!(steps.iter().all(|(_, quads)| *quads > 0), "{steps:?}");
}

#[creso_kit::test]
fn another_code_font_measures_the_blocks_again(cx: &mut TestAppContext) {
    same_in_both(cx, |chat| {
        chat.stream(&answer());
        let before = chat.shown();
        chat.cx.update(|window, cx| {
            Theme::global_mut(cx).tokens.typography.mono_md.size = px(30.0);
            window.refresh();
        });
        chat.cx.run_until_parked();
        let after = chat.shown();
        assert_ne!(before.answer, after.answer, "code is taller");
        after
    });
}

/// A host that dropped the state of an answer and makes another one for the same text shows it as
/// before in the first frame, without laying out the blocks out of view.
#[creso_kit::test]
fn another_state_of_the_same_text_takes_over_the_heights(cx: &mut TestAppContext) {
    let mut chat = Fixture::open(true, cx);
    chat.stream(&answer());
    chat.scroll(2600.0);
    while chat.shown().code_blocks.is_empty() {
        chat.scroll(50.0);
    }
    let before = chat.shown();
    let text = chat.text.clone();
    chat.code_blocks_built.store(0, Ordering::Relaxed);
    chat.chat.update(&mut chat.cx, |chat, cx| {
        let measured = chat.answer.read(cx).measured_blocks();
        chat.answer = cx.new(|cx| {
            let mut state = TextViewState::markdown(&text, cx);
            assert!(state.is_parsing(), "the text is parsed in the background");
            state.finish_parsing(cx);
            assert!(!state.is_parsing());
            state.set_measured_blocks(measured);
            state
        });
        cx.notify();
    });
    chat.cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    let built = chat.code_blocks_built.load(Ordering::Relaxed);
    assert!((1..SECTIONS / 2).contains(&built), "{built} blocks built");
    assert_eq!(chat.shown(), before);

    // The result of the background parse, which lands now, changes nothing.
    chat.cx.run_until_parked();
    assert!(chat.built_in_next_frame() < SECTIONS / 2);
    assert_eq!(chat.shown(), before);
}

/// Heights of a longer text than the state has must not reach past its blocks.
#[creso_kit::test]
fn heights_of_a_longer_text_do_not_break_a_shorter_one(cx: &mut TestAppContext) {
    let mut chat = Fixture::open(true, cx);
    chat.stream(&answer());
    chat.chat.update(&mut chat.cx, |chat, cx| {
        let measured = chat.answer.read(cx).measured_blocks();
        chat.answer = cx.new(|cx| {
            let mut state = TextViewState::markdown(&section(0), cx);
            state.set_measured_blocks(measured);
            state
        });
        cx.notify();
    });
    chat.cx.run_until_parked();
    assert_eq!(chat.shown().code_blocks.len(), 1);
}

#[creso_kit::test]
fn tab_reaches_every_code_block_from_a_focused_one(cx: &mut TestAppContext) {
    let mut chat = Fixture::open(true, cx);
    chat.stream(&answer());
    assert!(chat.built_in_next_frame() < SECTIONS / 2);
    chat.cx.update(Window::focus_next);
    chat.cx.run_until_parked();
    assert_eq!(chat.built_in_next_frame(), SECTIONS);
    chat.cx.update(Window::blur);
    chat.cx.run_until_parked();
    assert!(chat.built_in_next_frame() < SECTIONS / 2);
}

/// Every kind of block that keeps its height, each followed by a code block to count.
fn every_kind_of_block() -> String {
    let kinds = [
        "# One",
        "### Three",
        "###### Six",
        "Line one  \nline two\nand [a link](https://example.invalid).",
        "---",
        "1. first\n2. second\n\n   with a paragraph\n   - nested\n     - deeper",
        "- [x] done\n- [ ] open",
        "> quoted\n>\n> - with a list\n>\n> ```\n> and code\n> ```",
        "| left | right |\n|:--|--:|\n| a longer cell that wraps in the narrow list | `b` |\n| c | |",
        "    indented code",
        "<p align=\"center\">Some <b>HTML</b></p>",
        "[name]: https://example.invalid",
        "$$\nx\n$$",
    ];
    (0..SECTIONS)
        .map(|index| {
            let kind = kinds.get(index % kinds.len()).copied().unwrap_or_default();
            format!("{kind}\n\n```rust\ncode_{index}\n```\n\n")
        })
        .collect::<Vec<_>>()
        .concat()
}

#[creso_kit::test]
fn no_kind_of_block_is_measured_again(cx: &mut TestAppContext) {
    let most_built = Cell::new(0);
    same_in_both(cx, |chat| {
        chat.stream(&every_kind_of_block());
        most_built.set(0);
        [0.0; 20].map(|_| {
            chat.scroll(150.0);
            // A block of another height than remembered would have all after it laid out again.
            most_built.set(most_built.get().max(chat.built_in_next_frame()));
            chat.shown()
        })
    });
    assert!(
        (1..SECTIONS / 2).contains(&most_built.get()),
        "{} code blocks were built in one frame",
        most_built.get()
    );
}

#[creso_kit::test]
fn another_width_measures_the_blocks_again(cx: &mut TestAppContext) {
    same_in_both(cx, |chat| {
        chat.stream(&answer());
        [250.0, 330.0].map(|width| {
            chat.chat.update(&mut chat.cx, |chat, cx| {
                chat.width = px(width);
                cx.notify();
            });
            chat.cx.run_until_parked();
            let resized = chat.shown();
            chat.stream("More text after the resize. ");
            (resized, chat.shown())
        })
    });
}

#[creso_kit::test]
fn replacing_the_text_forgets_the_old_blocks(cx: &mut TestAppContext) {
    same_in_both(cx, |chat| {
        chat.stream(&answer());
        chat.text = String::from("# New\n\nAnother **answer**.\n\n");
        chat.stream(&(SECTIONS / 2..SECTIONS).map(section).collect::<String>());
        chat.shown()
    });
}

#[creso_kit::test]
fn a_selection_copies_the_blocks_it_covers(cx: &mut TestAppContext) {
    let copied = same_in_both(cx, |chat| {
        chat.stream(&answer());
        // On the text of the last code block.
        let selected = chat.drag(point(px(60.0), px(30.0)), point(px(200.0), px(280.0)));
        // More text and a scroll while the selection stands.
        chat.stream("The answer goes on. ");
        chat.scroll(1500.0);
        (selected, chat.cx.update(TextSelection::selected_text))
    });
    assert!(copied.0.len() > 20, "text was selected: {copied:?}");
}

#[creso_kit::test]
fn a_selection_from_another_message_copies_the_blocks_it_covers(cx: &mut TestAppContext) {
    let copied = same_in_both(cx, |chat| {
        chat.stream(&answer());
        chat.scroll(100_000.0);
        let selected = chat.drag(point(px(12.0), px(10.0)), point(px(200.0), px(280.0)));
        chat.scroll(-1500.0);
        (selected, chat.cx.update(TextSelection::selected_text))
    });
    assert!(
        copied.0.contains("question") && copied.0.contains("Part 0"),
        "both messages are selected: {copied:?}"
    );
}
