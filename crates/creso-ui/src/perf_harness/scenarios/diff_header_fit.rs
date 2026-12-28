//! Layout checks for the Git diff preview header (#162): at every window width the close button
//! stays inside the header, and the actions that do not fit move into the `…` menu.
//!
//! These count no renders; they reuse the headless workspace of the render-count scenarios to
//! measure the real header layout.

use creso_core::SidebarPosition;
use creso_kit::component::diff::{DiffFile, DiffState};
use creso_kit::{AppContext as _, Bounds, Pixels, TestAppContext, VisualTestContext, px, size};

use super::super::fixture::{Harness, OpenFile};
use crate::git_panel::ActiveDiffView;
use crate::window_chrome::{TRAFFIC_LIGHT_INSET, has_traffic_lights};

/// Slack for sub-pixel layout rounding when comparing edges.
const EPSILON: f32 = 0.5;

/// Element ids of the five actions an unstaged text diff with hunks offers.
const ACTIONS: [&str; 5] = [
    "diff-toggle-mode",
    "diff-hunk-apply",
    "diff-hunk-discard",
    "diff-stage-toggle",
    "diff-open-in-editor",
];

const PATH: &str = "src/some/deeply/nested/module/with_a_rather_long_file_name_for_testing.rs";

const PATCH: &str = "diff --git a/src/some/deeply/nested/module/with_a_rather_long_file_name_for_testing.rs b/src/some/deeply/nested/module/with_a_rather_long_file_name_for_testing.rs
--- a/src/some/deeply/nested/module/with_a_rather_long_file_name_for_testing.rs
+++ b/src/some/deeply/nested/module/with_a_rather_long_file_name_for_testing.rs
@@ -1,3 +1,3 @@
 one
-two
+TWO
 three
";

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn diff_header_keeps_its_buttons_reachable(cx: &TestAppContext) {
    let harness = Harness::boot(
        "diff_header_keeps_its_buttons_reachable",
        OpenFile::Main,
        cx,
    );
    harness.update_workspace(cx, |workspace, _, cx| {
        let files = DiffFile::parse(PATCH).unwrap_or_default();
        let state = cx.new(|cx| DiffState::new(files, cx));
        workspace.agent_fullscreen_open = false;
        // Nothing but the diff is at the left edge, where macOS draws the window buttons
        // and the app menu button sits elsewhere.
        workspace.config.agent_dock_visible = false;
        workspace.config.sidebar_position = SidebarPosition::Right;
        workspace.git.active_diff = Some(ActiveDiffView {
            repo_root: std::path::PathBuf::from("/tmp"),
            rel_path: PATH.to_owned(),
            staged: false,
            untracked: false,
            commit_rev: None,
            content_fingerprint: 0,
            refresh_failure: None,
            hunks: creso_git::parse_unified_hunks(PATCH),
            encoding: creso_core::TextEncoding::Utf8,
            state: Some(state),
            image: None,
        });
        cx.notify();
    });

    let mut saw_all_inline = false;
    let mut saw_overflow = false;
    for width in [2400.0, 1600.0, 1200.0, 1000.0, 900.0, 800.0, 700.0] {
        let mut window_cx = VisualTestContext::from_window(harness.window, cx);
        window_cx.simulate_resize(size(px(width), px(900.0)));
        for _ in 0..3 {
            window_cx.update(|window, _| window.refresh());
            window_cx.run_until_parked();
        }
        let header = window_cx.debug_bounds("diff-header");
        assert!(header.is_some(), "no diff header at window width {width}");
        let header = header.unwrap_or_default();
        let corner = if has_traffic_lights() {
            TRAFFIC_LIGHT_INSET
        } else {
            window_cx
                .debug_bounds("app-menu-button")
                .map_or(f32::INFINITY, |menu| f32::from(menu.right()))
        };
        assert!(
            f32::from(header.left()) >= corner - EPSILON,
            "the title is under the traffic lights or the menu button ({header:?})"
        );
        // On macOS the room of the traffic lights moves the window.
        let drag = window_cx.debug_bounds("diff-title-drag");
        assert_eq!(drag.is_none(), has_traffic_lights(), "at width {width}");
        if let (Some(drag), Some(title)) = (drag, window_cx.debug_bounds("diff-header-title")) {
            assert_eq!(drag, title, "the title does not move the window");
            let missing = f32::from(header.size.height - drag.size.height);
            assert!(missing < 1.5, "{missing} px of the header do not");
        }
        let close = window_cx.debug_bounds("diff-close-btn");
        let more = window_cx.debug_bounds("diff-header-more");
        let inline: Vec<Bounds<Pixels>> = ACTIONS
            .iter()
            .filter_map(|id| window_cx.debug_bounds(id))
            .collect();
        let context = format!(
            "window {width}: header {header:?}, close {close:?}, more {more:?}, inline {inline:?}"
        );
        assert!(close.is_some(), "no close button ({context})");
        let close = close.unwrap_or_default();
        assert!(
            f32::from(close.right() - header.right()) < EPSILON && close.left() >= header.left(),
            "the close button leaves the header ({context})"
        );
        for action in inline.iter().chain(more.iter()) {
            assert!(
                f32::from(action.right() - close.left()) < EPSILON,
                "an action overlaps the close button ({context})"
            );
        }
        if more.is_some() {
            saw_overflow = true;
            assert!(inline.len() < ACTIONS.len(), "{context}");
        } else {
            assert_eq!(
                inline.len(),
                ACTIONS.len(),
                "an action is missing ({context})"
            );
            saw_all_inline = true;
        }
        tracing::info!("{context}");
    }
    assert!(saw_all_inline, "no width showed every action inline");
    assert!(saw_overflow, "no width moved actions into the menu");
}
