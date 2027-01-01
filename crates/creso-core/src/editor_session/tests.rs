use std::error::Error;
use std::path::{Path, PathBuf};

use super::{
    EditorSession, FileView, LayoutNode, SavedAxis, clamp_point, offset_from_scroll_top,
    scroll_top_from_offset,
};
use crate::{AppSession, DocumentId, SplitAxis, SplitNode, SplitTree, WindowSession};

fn path(name: &str) -> PathBuf {
    PathBuf::from("/project").join(name)
}

fn sample() -> EditorSession {
    EditorSession {
        layout: vec![
            LayoutNode::split(SavedAxis::Vertical, 0.3),
            LayoutNode::pane(vec![path("a.rs"), path("b.rs")], Some(path("b.rs"))),
            LayoutNode::split(SavedAxis::Horizontal, 0.6),
            LayoutNode::pane(vec![path("c.rs")], None),
            LayoutNode::pane(vec![path("a.rs")], Some(path("a.rs"))),
        ],
        focused_pane: 1,
        files: vec![
            FileView {
                path: path("b.rs"),
                line: 120,
                column: 4,
                anchor_line: Some(118),
                anchor_column: Some(0),
                scroll_top: 2048,
            },
            FileView {
                path: path("c.rs"),
                line: 3,
                ..FileView::default()
            },
        ],
    }
}

/// Document ids for the sample files: `a.rs` = 1, `b.rs` = 2, `c.rs` = 3.
fn doc_of(path: &Path) -> Option<DocumentId> {
    match path.file_name()?.to_str()? {
        "a.rs" => Some(DocumentId::new(1)),
        "b.rs" => Some(DocumentId::new(2)),
        "c.rs" => Some(DocumentId::new(3)),
        _ => None,
    }
}

fn path_of(id: DocumentId) -> Option<PathBuf> {
    match id.raw() {
        1 => Some(path("a.rs")),
        2 => Some(path("b.rs")),
        3 => Some(path("c.rs")),
        _ => None,
    }
}

#[test]
fn window_session_round_trips_the_editor_layout() -> Result<(), Box<dyn Error>> {
    let session = AppSession {
        windows: vec![WindowSession {
            view: None,
            overview: false,
            project_path: Some(PathBuf::from("/project")),
            open_files: vec![path("a.rs"), path("b.rs"), path("c.rs")],
            active_file: Some(path("a.rs")),
            geometry: None,
            editor: sample(),
        }],
        ..AppSession::default()
    };
    let text = toml::to_string_pretty(&session)?;
    let parsed: AppSession = toml::from_str(&text)?;
    assert_eq!(parsed, session);
    Ok(())
}

#[test]
fn old_window_session_without_the_layout_still_loads() -> Result<(), Box<dyn Error>> {
    let text = "schema_version = 1\n\n[[windows]]\nproject_path = \"/project\"\n\
                open_files = [\"/project/a.rs\"]\nactive_file = \"/project/a.rs\"\n";
    let parsed: AppSession = toml::from_str(text)?;
    let window = parsed.windows.first().ok_or("window missing")?;
    assert_eq!(window.open_files, vec![path("a.rs")]);
    assert!(window.editor.is_empty());
    Ok(())
}

#[test]
fn damaged_layout_does_not_cost_the_rest_of_the_session() -> Result<(), Box<dyn Error>> {
    let text = "schema_version = 1\n\n[[windows]]\nopen_files = [\"/project/a.rs\"]\n\n\
                [windows.editor]\nfocused_pane = \"first\"\n";
    let parsed: AppSession = toml::from_str(text)?;
    let window = parsed.windows.first().ok_or("window missing")?;
    assert_eq!(window.open_files, vec![path("a.rs")]);
    assert!(window.editor.is_empty());
    Ok(())
}

#[test]
fn session_with_a_layout_reads_in_the_older_schema() -> Result<(), Box<dyn Error>> {
    /// `WindowSession` as versions before the saved layout knew it.
    #[derive(serde::Deserialize)]
    struct OldWindow {
        open_files: Vec<PathBuf>,
        active_file: Option<PathBuf>,
    }
    #[derive(serde::Deserialize)]
    struct OldSession {
        windows: Vec<OldWindow>,
    }
    let session = AppSession {
        windows: vec![WindowSession {
            view: None,
            overview: false,
            open_files: vec![path("a.rs")],
            active_file: Some(path("a.rs")),
            editor: sample(),
            ..WindowSession::default()
        }],
        ..AppSession::default()
    };
    let old: OldSession = toml::from_str(&toml::to_string_pretty(&session)?)?;
    let window = old.windows.first().ok_or("window missing")?;
    assert_eq!(window.open_files, vec![path("a.rs")]);
    assert_eq!(window.active_file, Some(path("a.rs")));
    Ok(())
}

#[test]
fn empty_editor_session_is_not_written() -> Result<(), Box<dyn Error>> {
    let text = toml::to_string_pretty(&WindowSession::default())?;
    assert!(!text.contains("editor"));
    Ok(())
}

#[test]
fn split_tree_round_trips_through_saved_nodes() -> Result<(), Box<dyn Error>> {
    let saved = sample();
    let tree = SplitTree::from_saved(&saved.layout, saved.focused_pane, doc_of)
        .ok_or("layout not restored")?;
    assert_eq!(tree.pane_count(), 3);
    assert_eq!(tree.active_document(), Some(DocumentId::new(3)));
    let (nodes, focused) = tree.to_saved(path_of);
    assert_eq!(focused, saved.focused_pane);
    // The pane without an active tab comes back with its last tab active.
    let mut expected = saved.layout;
    if let Some(node) = expected.get_mut(3) {
        node.active = Some(path("c.rs"));
    }
    assert_eq!(nodes, expected);
    Ok(())
}

#[test]
fn missing_files_drop_their_tabs_and_empty_panes() -> Result<(), Box<dyn Error>> {
    let saved = sample();
    // c.rs is gone: its pane disappears and the inner split collapses into the a.rs pane.
    let tree = SplitTree::from_saved(&saved.layout, saved.focused_pane, |path| {
        doc_of(path).filter(|id| id.raw() != 3)
    })
    .ok_or("layout not restored")?;
    assert_eq!(tree.pane_count(), 2);
    let SplitNode::Split { axis, ratio, .. } = tree.root() else {
        return Err("expected a split root".into());
    };
    assert_eq!(*axis, SplitAxis::Vertical);
    assert!((ratio - 0.3).abs() < f32::EPSILON);
    // The focused pane is gone, so the first pane is focused.
    assert_eq!(tree.active_document(), Some(DocumentId::new(2)));
    assert!(SplitTree::from_saved(&saved.layout, 0, |_| None).is_none());
    Ok(())
}

#[test]
fn damaged_node_lists_are_not_restored() {
    let split = LayoutNode::split(SavedAxis::Vertical, 0.5);
    let pane = LayoutNode::pane(vec![path("a.rs")], None);
    // A split without its second child.
    assert!(SplitTree::from_saved(&[split.clone(), pane.clone()], 0, doc_of).is_none());
    // Nodes left over after the tree.
    assert!(SplitTree::from_saved(&[pane.clone(), pane.clone()], 0, doc_of).is_none());
    assert!(SplitTree::from_saved(&[], 0, doc_of).is_none());
    // Nested deeper than any real layout.
    let mut deep = vec![split; 200];
    deep.extend(std::iter::repeat_n(pane, 201));
    assert!(SplitTree::from_saved(&deep, 0, doc_of).is_none());
}

#[test]
fn out_of_range_ratios_and_focus_are_clamped() -> Result<(), Box<dyn Error>> {
    let nodes = [
        LayoutNode::split(SavedAxis::Horizontal, f32::NAN),
        LayoutNode::pane(vec![path("a.rs")], Some(path("missing.rs"))),
        LayoutNode::split(SavedAxis::Vertical, 7.0),
        LayoutNode::pane(vec![path("b.rs")], None),
        LayoutNode::pane(vec![path("c.rs")], None),
    ];
    let tree = SplitTree::from_saved(&nodes, 99, doc_of).ok_or("layout not restored")?;
    let (saved, focused) = tree.to_saved(path_of);
    assert_eq!(focused, 0);
    let ratios: Vec<f32> = saved
        .iter()
        .filter(|n| n.split.is_some())
        .map(|n| n.ratio)
        .collect();
    assert_eq!(
        ratios,
        vec![crate::DEFAULT_SPLIT_RATIO, crate::MAX_SPLIT_RATIO]
    );
    assert_eq!(tree.active_document(), Some(DocumentId::new(1)));
    Ok(())
}

#[test]
fn positions_past_the_end_move_to_the_last_line() {
    assert_eq!(clamp_point((3, 7), 10), (3, 7));
    assert_eq!(clamp_point((9, 7), 10), (9, 7));
    assert_eq!(clamp_point((10, 7), 10), (9, u32::MAX));
    assert_eq!(clamp_point((500, 0), 1), (0, u32::MAX));
    assert_eq!(clamp_point((2, 2), 0), (0, u32::MAX));
}

#[test]
fn anchor_defaults_to_the_caret() {
    let view = FileView {
        line: 5,
        column: 2,
        ..FileView::default()
    };
    assert_eq!(view.anchor(), (5, 2));
    assert!(!view.is_origin());
    assert!(FileView::default().is_origin());
}

#[test]
fn same_layout_ignores_file_positions() {
    let mut moved = sample();
    if let Some(view) = moved.files.first_mut() {
        view.line += 1;
    }
    assert!(sample().same_layout(&moved));
    assert_ne!(sample(), moved);
    moved.focused_pane = 0;
    assert!(!sample().same_layout(&moved));
}

#[test]
fn scroll_offsets_convert_to_saved_positions_and_back() {
    assert_eq!(scroll_top_from_offset(-512.4), 512);
    assert_eq!(scroll_top_from_offset(0.0), 0);
    assert_eq!(scroll_top_from_offset(12.0), 0);
    assert_eq!(scroll_top_from_offset(f64::NAN), 0);
    assert_eq!(scroll_top_from_offset(f64::NEG_INFINITY), 0);
    assert_eq!(scroll_top_from_offset(-1e20), u32::MAX);
    assert!((offset_from_scroll_top(512) + 512.0).abs() < f64::EPSILON);
}

#[test]
fn caret_moves_alone_do_not_change_the_tracked_window_snapshot() {
    let saved = WindowSession {
        open_files: vec![path("a.rs"), path("b.rs"), path("c.rs")],
        editor: sample(),
        ..WindowSession::default()
    };
    // A title update carries the layout but no positions.
    let mut layout_only = saved.clone();
    layout_only.editor.files.clear();
    assert!(!saved.differs_from(&layout_only, false));
    let mut tracked = saved.clone();
    tracked.replace_with(layout_only.clone(), false);
    assert_eq!(tracked, saved);

    // A save point with fresh positions writes them.
    let mut moved = saved.clone();
    if let Some(view) = moved.editor.files.first_mut() {
        view.line = 7;
    }
    assert!(saved.differs_from(&moved, true));
    assert!(!saved.differs_from(&saved.clone(), true));
    tracked.replace_with(moved.clone(), true);
    assert_eq!(tracked, moved);

    // A new split is a change even without positions.
    layout_only.editor.layout.truncate(2);
    assert!(saved.differs_from(&layout_only, false));

    // Positions of files that closed are not carried over.
    let mut closed = layout_only;
    closed.open_files.retain(|file| file != &path("c.rs"));
    tracked.replace_with(closed, false);
    let kept: Vec<PathBuf> = tracked
        .editor
        .files
        .iter()
        .map(|v| v.path.clone())
        .collect();
    assert_eq!(kept, vec![path("b.rs")]);
}

#[cfg(unix)]
#[test]
fn retain_utf8_paths_drops_only_non_utf8_tabs_and_positions() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let bad = PathBuf::from("/project").join(OsStr::from_bytes(b"bad\xff.rs"));
    let mut session = EditorSession {
        layout: vec![
            LayoutNode::split(SavedAxis::Horizontal, 0.5),
            LayoutNode::pane(vec![path("a.rs"), bad.clone()], Some(bad.clone())),
            LayoutNode::pane(vec![path("b.rs")], Some(path("b.rs"))),
        ],
        focused_pane: 1,
        files: vec![
            FileView {
                path: bad,
                line: 2,
                ..FileView::default()
            },
            FileView {
                path: path("b.rs"),
                line: 7,
                ..FileView::default()
            },
        ],
    };
    session.retain_utf8_paths();
    assert_eq!(
        session.layout,
        vec![
            LayoutNode::split(SavedAxis::Horizontal, 0.5),
            LayoutNode::pane(vec![path("a.rs")], None),
            LayoutNode::pane(vec![path("b.rs")], Some(path("b.rs"))),
        ]
    );
    assert_eq!(session.files.len(), 1);
    assert_eq!(
        session.files.first().map(|view| view.path.clone()),
        Some(path("b.rs"))
    );
}
