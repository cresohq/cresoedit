//! Tests of the patch in `kit/creso-kit-engine` (`window/a11y/delta.rs`) and `kit/creso-kit-base`
//! (`input/base/a11y_text.rs`) that tells a screen reader only what changed since the last
//! frame.
//!
//! The updates are applied one after another, as the platform's adapter applies them, and the
//! result has to be the whole tree that a newly attached screen reader gets.

use std::collections::HashMap;

use accesskit_consumer::{NodeRef, Tree, TreeChangeHandler};
use creso_kit::accesskit::{Node, NodeId, Role, TreeUpdate};
use creso_kit::component::input::{Editor, EditorState, Position};
use creso_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    TestAppContext, VisualTestContext, Window, div, px,
};
use proptest::prelude::*;

const LINES: usize = 400;

struct Page {
    editor: Entity<EditorState>,
    note: Option<Entity<EditorState>>,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        let note = self.note.as_ref().map(|note| {
            let note = Editor::new(note);
            div().w(px(300.0)).h(px(60.0)).child(note)
        });
        let editor = div().w(px(300.0)).h(px(200.0));
        div()
            .size_full()
            .children(note)
            .child(editor.child(Editor::new(&self.editor)))
    }
}

struct Ignore;

impl TreeChangeHandler for Ignore {
    fn node_added(&mut self, _: &NodeRef<'_>) {}
    fn node_updated(&mut self, _: &NodeRef<'_>, _: &NodeRef<'_>) {}
    fn focus_moved(&mut self, _: Option<&NodeRef<'_>>, _: Option<&NodeRef<'_>>) {}
    fn node_removed(&mut self, _: &NodeRef<'_>) {}
}

/// What a screen reader holds: AccessKit's own tree, which panics on an update that does not
/// fit it, and the nodes to compare.
struct Reader {
    tree: Tree,
    nodes: HashMap<NodeId, Node>,
    focus: NodeId,
}

const ROOT: NodeId = NodeId(0);

impl Reader {
    fn attach(update: TreeUpdate) -> Self {
        Self {
            nodes: update.nodes.iter().cloned().collect(),
            focus: update.focus,
            tree: Tree::new(update, true),
        }
    }

    fn apply(&mut self, update: TreeUpdate) {
        self.nodes.extend(update.nodes.iter().cloned());
        self.focus = update.focus;
        self.tree.update_and_process_changes(update, &mut Ignore);
        // Nodes that nothing refers to any more are gone.
        let mut kept = HashMap::new();
        let mut open = vec![ROOT];
        while let Some(id) = open.pop() {
            let Some(node) = self.nodes.remove(&id) else {
                panic!("{id:?} is missing or has two parents");
            };
            open.extend(node.children());
            kept.insert(id, node);
        }
        self.nodes = kept;
    }

    fn assert_same(&self, whole: &Self) {
        assert_eq!(self.focus, whole.focus);
        assert_eq!(self.nodes.len(), whole.nodes.len());
        for (id, node) in &whole.nodes {
            assert_eq!(self.nodes.get(id), Some(node), "{id:?}");
        }
    }
}

struct Fixture {
    cx: VisualTestContext,
    page: Entity<Page>,
    editor: Entity<EditorState>,
}

impl Fixture {
    fn open(text: &str, cx: &mut TestAppContext) -> Self {
        cx.update(creso_kit::component::init);
        let (page, cx) = cx.add_window_view(|window, cx| {
            let editor = cx.new(|cx| EditorState::new(window, cx).default_value(text.to_owned()));
            Page { editor, note: None }
        });
        let editor = page.read_with(cx, |page, _| page.editor.clone());
        let mut this = Self {
            cx: cx.clone(),
            page,
            editor,
        };
        this.cx.simulate_accessibility_activation();
        this.draw();
        this
    }

    fn draw(&mut self) {
        self.cx.run_until_parked();
        self.cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    /// The updates since the last call, the last of them drawn now.
    fn updates(&mut self) -> Vec<TreeUpdate> {
        self.draw();
        self.cx.take_accessibility_updates()
    }

    /// The tree a screen reader gets that attaches now.
    fn whole(&mut self) -> Reader {
        self.cx.take_accessibility_updates();
        self.cx.simulate_accessibility_activation();
        let mut updates = self.updates().into_iter();
        let Some(whole) = updates.next() else {
            panic!("no tree was sent");
        };
        let mut reader = Reader::attach(whole);
        updates.for_each(|update| reader.apply(update));
        reader
    }

    fn set_text(&mut self, text: &str) {
        let (editor, text) = (self.editor.clone(), text.to_owned());
        self.cx.update(|window, cx| {
            editor.update(cx, |editor, cx| editor.set_value(text, window, cx));
        });
    }

    fn move_to(&mut self, line: u32) {
        let editor = self.editor.clone();
        self.cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.set_cursor_position(Position::new(line, 0), window, cx);
            });
        });
    }

    fn toggle_note(&mut self) {
        let page = self.page.clone();
        self.cx.update(|window, cx| {
            page.update(cx, |page, cx| {
                page.note = match page.note.take() {
                    Some(_) => None,
                    None => {
                        Some(cx.new(|cx| EditorState::new(window, cx).default_value("a\nnote")))
                    }
                };
                cx.notify();
            });
        });
    }
}

fn long_text() -> String {
    let lines: Vec<String> = (0..LINES).map(|line| format!("line {line}")).collect();
    lines.join("\n") + "\n"
}

fn text_runs(updates: &[TreeUpdate]) -> usize {
    let nodes = updates.iter().flat_map(|update| &update.nodes);
    nodes
        .filter(|(_, node)| node.role() == Role::TextRun)
        .count()
}

#[creso_kit::test]
fn an_edit_sends_only_the_lines_it_touched(cx: &mut TestAppContext) {
    let text = long_text();
    let mut fixture = Fixture::open(&text, cx);
    let whole = fixture.cx.take_accessibility_updates();
    assert!(text_runs(&whole) > LINES, "the first tree holds every line");

    fixture.set_text(&text.replacen("line 7\n", "line 7x\n", 1));
    assert_eq!(text_runs(&fixture.updates()), 1);

    // A new line moves every line below it, which does not change them. The line right
    // below may be described again, since its start is where the texts begin to differ.
    fixture.set_text(&format!(
        "new\n{}",
        text.replacen("line 7\n", "line 7x\n", 1)
    ));
    assert!(text_runs(&fixture.updates()) <= 2);

    // Moving the caret changes the editor, not its lines, and drawing again nothing.
    fixture.move_to(20);
    assert_eq!(text_runs(&fixture.updates()), 0);
    let idle = fixture.updates();
    assert!(!idle.is_empty(), "the frame was drawn");
    assert!(idle.iter().all(|update| update.nodes.is_empty()));
}

#[creso_kit::test]
fn a_newly_attached_screen_reader_gets_the_whole_tree(cx: &mut TestAppContext) {
    let mut fixture = Fixture::open(&long_text(), cx);
    fixture.updates();
    fixture.cx.simulate_accessibility_activation();
    let updates = fixture.updates();
    assert!(text_runs(&updates) > LINES);
}

#[derive(Clone, Debug)]
enum Step {
    Text(String),
    Caret(u32),
    Note,
    Draw,
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let step = prop_oneof![
        5 => "([ab]{0,2}\n){0,6}[ab ]{0,2}".prop_map(Step::Text),
        2 => (0..6_u32).prop_map(Step::Caret),
        1 => Just(Step::Note),
        1 => Just(Step::Draw),
    ];
    prop::collection::vec(step, 1..14)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn applied_updates_are_the_whole_tree(steps in steps()) {
        let mut cx = TestAppContext::single();
        let mut fixture = Fixture::open("a\nb\n", &mut cx);
        let mut reader = fixture.whole();
        for step in &steps {
            match step {
                Step::Text(text) => fixture.set_text(text),
                Step::Caret(line) => fixture.move_to(*line),
                Step::Note => fixture.toggle_note(),
                Step::Draw => {}
            }
            for update in fixture.updates() {
                reader.apply(update);
            }
        }
        reader.assert_same(&fixture.whole());
        cx.quit();
    }
}
