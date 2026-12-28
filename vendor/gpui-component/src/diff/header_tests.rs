use std::{cell::RefCell, rc::Rc};

use gpui::{
    AnyElement, App, AppContext, Context, Entity, IntoElement, ParentElement as _, Render,
    Styled as _, TestAppContext, VisualTestContext, Window, div, px,
};

use gpui_base::TestTextExt as _;

use super::{Diff, DiffFile, DiffLinePosition, DiffSide, DiffState, document::fixture};

fn single_file(patch: &str) -> DiffFile {
    let mut files = DiffFile::parse(patch).unwrap();
    assert_eq!(files.len(), 1, "the patch describes one file");
    files.remove(0)
}

struct Host {
    state: Entity<DiffState>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(600.))
            .h(px(400.))
            .child(Diff::new(&self.state).size_full())
    }
}

/// The text painted into a window showing the diff.
fn painted_texts(cx: &mut TestAppContext, state: Entity<DiffState>) -> Vec<String> {
    let (_, cx): (_, &mut VisualTestContext) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
    }
    cx.update(|window, _| {
        gpui_base::test_support::texts(window)
            .iter()
            .map(|text| text.text().to_owned())
            .collect()
    })
}

#[gpui::test]
fn a_file_without_rows_hides_its_change_statistics(cx: &mut TestAppContext) {
    cx.update(crate::init);

    // A mode-only change has no source rows, so a `+0 −0` in the header
    // would only repeat the notice that says there is no text change.
    let metadata_only =
        single_file("diff --git a/mode.txt b/mode.txt\nold mode 100644\nnew mode 100755\n");
    let state = cx.new(|cx| DiffState::new([metadata_only], cx));
    let texts = painted_texts(cx, state);
    assert!(
        !texts.iter().any(|text| text.starts_with('+')),
        "a file without rows shows no statistics: {texts:?}"
    );

    // A binary file has no rows either, only the marker that says so.
    let binary = single_file(
        "diff --git a/image.png b/image.png\nBinary files a/image.png and b/image.png differ\n",
    );
    let state = cx.new(|cx| DiffState::new([binary], cx));
    let texts = painted_texts(cx, state);
    assert!(
        !texts.iter().any(|text| text.starts_with('+')),
        "a binary file shows no statistics: {texts:?}"
    );

    // A file with rows keeps its statistics.
    let changed = single_file("--- a/file.txt\n+++ b/file.txt\n@@ -1 +1 @@\n-old\n+new\n");
    let state = cx.new(|cx| DiffState::new([changed], cx));
    let texts = painted_texts(cx, state);
    assert!(
        texts.iter().any(|text| text == "+1 −1"),
        "a changed file shows its statistics: {texts:?}"
    );
}
