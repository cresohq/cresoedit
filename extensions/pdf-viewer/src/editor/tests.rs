//! The editor with a fake PDF: canvas sizes, tiles with highlights, selection and copy, search,
//! page tools, saving and recovery.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use creso_extension_api::editors::{
    CanvasPoint, Changed, Effect, Input, InputParams, Modifiers, Overlay, PointerAction,
    RecoveryAction, RestoreParams, RestoreStep, Selection as GridSelection, TileParams, Tone,
};

use super::PdfEditor;
use crate::model::{Markup, PageSize, Rotation, SavePage, TextChar};
use crate::pdf::{Clip, Engine, Pdf};

/// Text "alpha beta" on every page, 10 points per character at y 10..20.
fn page_text() -> Vec<TextChar> {
    "alpha beta"
        .chars()
        .zip((0_u8..).map(|i| 10.0 * f32::from(i)))
        .map(|(c, x)| TextChar {
            c,
            rect: (c != ' ').then_some([x, 10.0, x + 10.0, 20.0]),
        })
        .collect()
}

type Saves = Rc<RefCell<Vec<(Vec<SavePage>, Vec<Markup>)>>>;

#[derive(Clone, Default)]
struct Fixture {
    count: usize,
    long_text: bool,
    /// A page whose text cannot be read.
    unreadable: Option<u32>,
    reads: Rc<RefCell<Vec<u32>>>,
}

struct FakePdf {
    fixture: Fixture,
    pages: Vec<PageSize>,
    saves: Saves,
}

impl Pdf for FakePdf {
    fn pages(&self) -> &[PageSize] {
        &self.pages
    }

    fn text(&self, page: u32) -> Result<Vec<TextChar>, String> {
        self.fixture.reads.borrow_mut().push(page);
        if self.fixture.unreadable == Some(page) {
            return Err("broken text layer".into());
        }
        if self.fixture.long_text {
            let mut chars = vec![TextChar { c: 'a', rect: None }; 4095];
            if page == 2047 {
                chars.push(TextChar {
                    c: '界',
                    rect: None,
                });
            }
            return Ok(chars);
        }
        if page == 2 {
            // The third page has no text.
            return Ok(Vec::new());
        }
        Ok(page_text())
    }

    fn render(&self, _page: u32, _rotation: Rotation, clip: Clip) -> Result<Vec<u8>, String> {
        let length = usize::try_from(clip.width * clip.height * 4).unwrap_or(0);
        Ok(vec![255; length])
    }

    fn save(&self, output: &Path, pages: &[SavePage], markup: &[Markup]) -> Result<(), String> {
        std::fs::write(output, b"%PDF saved").map_err(|error| error.to_string())?;
        self.saves
            .borrow_mut()
            .push((pages.to_vec(), markup.to_vec()));
        Ok(())
    }
}

struct FakeEngine {
    fixture: Fixture,
    saves: Saves,
}

impl Engine for FakeEngine {
    fn open(&self, _path: &Path) -> Result<Box<dyn Pdf>, String> {
        let page = PageSize {
            width: 200.0,
            height: 100.0,
        };
        Ok(Box::new(FakePdf {
            pages: vec![page; self.fixture.count],
            fixture: self.fixture.clone(),
            saves: Rc::clone(&self.saves),
        }))
    }
}

fn open(recovery: bool) -> Result<(PdfEditor, Saves, tempfile::TempDir), String> {
    let dir = tempfile::tempdir().map_err(|error| error.to_string())?;
    let path = dir.path().join("doc.pdf");
    std::fs::write(&path, b"%PDF").map_err(|error| error.to_string())?;
    let saves = Saves::default();
    let engine = FakeEngine {
        fixture: Fixture {
            count: 3,
            ..Fixture::default()
        },
        saves: Rc::clone(&saves),
    };
    Ok((PdfEditor::open(&engine, &path, recovery)?, saves, dir))
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

fn params(input: Input, view_page: Option<u32>) -> InputParams {
    InputParams {
        input,
        selection: GridSelection::default(),
        visible_rows: 0,
        view_page,
        clipboard_path: None,
    }
}

fn pointer(action: PointerAction, page: u32, x: f32, count: u8) -> InputParams {
    params(
        Input::Pointer {
            action,
            point: CanvasPoint { page, x, y: 15.0 },
            count,
            modifiers: Modifiers::default(),
        },
        Some(page),
    )
}

fn command(editor: &mut PdfEditor, id: &str, view_page: u32) -> Effect {
    editor.input(params(Input::Command { id: id.into() }, Some(view_page)))
}

fn overlays(effect: &Effect) -> Vec<Overlay> {
    effect
        .canvas
        .as_ref()
        .and_then(|update| update.overlays.clone())
        .unwrap_or_default()
}

fn page_sizes(editor: &PdfEditor) -> Vec<(u32, u32)> {
    editor.layout().canvas.map_or_else(Vec::new, |canvas| {
        canvas.pages.iter().map(|p| (p.width, p.height)).collect()
    })
}

#[test]
fn pages_become_a_canvas_and_rotation_swaps_their_sides() -> Result<(), String> {
    let (mut editor, _, _dir) = open(false)?;
    assert_eq!(page_sizes(&editor), [(200, 100); 3]);
    let layout = editor.layout();
    assert_eq!(layout.recovery_format, None);
    assert!(layout.toolbar.iter().any(|tool| tool.id == "find"));
    let effect = command(&mut editor, "rotate-right", 1);
    assert_eq!(effect.changed, Changed::All);
    assert_eq!(effect.dirty, Some(true));
    assert_eq!(page_sizes(&editor), [(200, 100), (100, 200), (200, 100)]);
    // A point on the turned page maps back to the source page.
    let source = editor.source_point(1, (90.0, 5.0));
    assert_eq!(source, Some((5.0, 10.0)));
    Ok(())
}

#[test]
fn tiles_are_rgba_of_the_requested_size_with_highlights_multiplied_in() -> Result<(), String> {
    let (mut editor, _, _dir) = open(false)?;
    editor.input(pointer(PointerAction::Down, 0, 1.0, 2));
    let effect = command(&mut editor, "highlight", 0);
    assert_eq!(effect.changed, Changed::All);
    let tile = TileParams {
        page: 0,
        scale: 1.0,
        x: 0,
        y: 0,
        width: 64,
        height: 32,
        path: String::new(),
    };
    let (_, pixels) = editor.tile(&tile)?;
    assert_eq!(pixels.len(), 64 * 32 * 4);
    let pixel = |x: usize, y: usize| pixels.get((y * 64 + x) * 4..(y * 64 + x) * 4 + 4);
    // "alpha" spans x 0..50, y 10..20: yellow multiplied onto white.
    assert_eq!(pixel(5, 15), Some(&[255, 226, 64, 255][..]));
    assert_eq!(pixel(5, 25), Some(&[255, 255, 255, 255][..]));
    assert_eq!(pixel(60, 15), Some(&[255, 255, 255, 255][..]));
    assert!(editor.tile(&TileParams { page: 9, ..tile }).is_err());
    Ok(())
}

#[test]
fn drag_selects_text_as_overlays_and_copy_returns_it() -> Result<(), String> {
    let (mut editor, _, _dir) = open(false)?;
    let pressed = editor.input(pointer(PointerAction::Down, 0, 1.0, 1));
    assert!(overlays(&pressed).is_empty(), "a caret draws nothing");
    let dragged = editor.input(pointer(PointerAction::Drag, 0, 38.0, 0));
    let shapes = overlays(&dragged);
    assert!(matches!(
        shapes.as_slice(),
        [Overlay::Rect { tone: Tone::Accent, filled: true, region }]
            if close(region.width, 40.0) && region.page == 0
    ));
    assert!(dragged.layout.is_some(), "Highlight became available");
    let further = editor.input(pointer(PointerAction::Drag, 0, 48.0, 0));
    assert!(further.layout.is_none(), "no new layout per drag step");
    // Below the pressed page, the drag continues on the next page (pages are 100 high).
    let across = editor.input(params(
        Input::Pointer {
            action: PointerAction::Drag,
            point: CanvasPoint {
                page: 0,
                x: 18.0,
                y: 115.0,
            },
            count: 0,
            modifiers: Modifiers::default(),
        },
        Some(0),
    ));
    assert_eq!(overlays(&across).len(), 2, "both pages show a selection");
    let both = editor.input(params(Input::Copy, Some(0)));
    assert_eq!(both.clipboard.as_deref(), Some("alpha beta\nal"));
    editor.input(pointer(PointerAction::Drag, 0, 48.0, 0));
    editor.input(pointer(PointerAction::Up, 0, 48.0, 0));
    let copied = editor.input(params(Input::Copy, Some(0)));
    assert_eq!(copied.clipboard.as_deref(), Some("alpha"));
    // Select all spans every page; pages are joined by line breaks (the third has no text).
    editor.input(params(Input::SelectAll, Some(0)));
    let all = editor.input(params(Input::Copy, Some(0)));
    assert_eq!(all.clipboard.as_deref(), Some("alpha beta\nalpha beta"));
    let cleared = editor.input(params(
        Input::Key {
            key: "escape".into(),
            modifiers: Modifiers::default(),
        },
        Some(0),
    ));
    assert_eq!(overlays(&cleared), Vec::new());
    Ok(())
}

#[test]
fn large_copy_stops_before_a_split_character_and_preserves_cached_pages() -> Result<(), String> {
    let engine = FakeEngine {
        saves: Saves::default(),
        fixture: Fixture {
            count: 4000,
            long_text: true,
            ..Fixture::default()
        },
    };
    let mut editor = PdfEditor::open(&engine, Path::new("fake.pdf"), false)?;
    editor.input(params(Input::SelectAll, Some(0)));
    let cached = editor.text.clone();
    engine.fixture.reads.borrow_mut().clear();
    let text = editor
        .input(params(Input::Copy, Some(0)))
        .clipboard
        .unwrap_or_default();
    assert_eq!(text.len(), creso_extension_api::editors::MAX_CLIPBOARD - 1);
    assert_eq!(text.lines().count(), 2048);
    assert_eq!(engine.fixture.reads.borrow().last(), Some(&2047));
    assert_eq!(editor.text.len(), cached.len());
    for (page, chars) in cached {
        assert!(
            editor
                .text
                .get(&page)
                .is_some_and(|entry| Rc::ptr_eq(entry, &chars))
        );
    }
    Ok(())
}

#[test]
fn view_changes_refresh_selection_and_rank_matches_without_redrawing() -> Result<(), String> {
    let engine = FakeEngine {
        saves: Saves::default(),
        fixture: Fixture {
            count: 600,
            ..Fixture::default()
        },
    };
    let mut editor = PdfEditor::open(&engine, Path::new("fake.pdf"), false)?;
    let first = editor.input(params(Input::SelectAll, Some(0)));
    let selected = |effect: &Effect| {
        overlays(effect).iter().any(|shape| {
            matches!(shape,
        Overlay::Rect { region, tone: Tone::Accent, .. } if region.page == 19)
        })
    };
    assert!(!selected(&first));
    assert!(first.canvas.is_some_and(|update| update.view_events));
    let moved = editor.input(params(Input::Select, Some(19)));
    assert!(selected(&moved));
    assert!(moved.layout.is_none());
    assert!(
        moved
            .canvas
            .is_some_and(|update| update.redraw.is_empty() && update.reveal.is_none())
    );
    editor.input(pointer(PointerAction::Down, 0, 0.0, 1));
    let mut shift = pointer(PointerAction::Down, 40, 50.0, 1);
    if let Input::Pointer { modifiers, .. } = &mut shift.input {
        modifiers.shift = true;
    }
    editor.input(shift);
    assert!(selected(&editor.input(params(Input::Select, Some(19)))));
    editor.input(params(
        Input::Submit {
            id: "find".into(),
            text: "beta".into(),
            backwards: false,
        },
        Some(0),
    ));
    let found = overlays(&editor.input(params(Input::Select, Some(590))));
    assert!(
        matches!(found.first(), Some(Overlay::Rect { region, tone: Tone::Warning, .. }) if region.page == 0)
    );
    assert!(found.iter().any(|shape| matches!(shape, Overlay::Rect { region, tone: Tone::Highlight, .. } if region.page == 590)));
    Ok(())
}

#[test]
fn find_steps_through_matches_reveals_them_and_counts() -> Result<(), String> {
    let (mut editor, _, _dir) = open(false)?;
    let submit = |text: &str, backwards: bool| {
        params(
            Input::Submit {
                id: "find".into(),
                text: text.into(),
                backwards,
            },
            Some(0),
        )
    };
    let first = editor.input(submit("BETA", false));
    assert_eq!(first.prompt_message.as_deref(), Some("1 of 2"));
    let reveal = first.canvas.as_ref().and_then(|update| update.reveal);
    assert!(reveal.is_some_and(|region| region.page == 0 && close(region.x, 60.0)));
    let shapes = overlays(&first);
    assert_eq!(
        shapes
            .iter()
            .filter(|shape| matches!(
                shape,
                Overlay::Rect {
                    tone: Tone::Warning,
                    ..
                }
            ))
            .count(),
        1
    );
    assert_eq!(shapes.len(), 2, "the other match is drawn too");
    // The current match comes before a selection, so a large one cannot push it out.
    let selected = editor.input(params(Input::SelectAll, Some(0)));
    let selected = overlays(&selected);
    assert!(selected.len() > 2, "the selection is drawn");
    assert!(matches!(
        selected.first(),
        Some(Overlay::Rect {
            tone: Tone::Warning,
            ..
        })
    ));
    let next = editor.input(submit("BETA", false));
    assert_eq!(next.prompt_message.as_deref(), Some("2 of 2"));
    assert!(
        next.canvas
            .and_then(|update| update.reveal)
            .is_some_and(|region| region.page == 1)
    );
    let back = editor.input(submit("BETA", true));
    assert_eq!(back.prompt_message.as_deref(), Some("1 of 2"));
    command(&mut editor, "match-case", 0);
    let none = editor.input(submit("BETA", false));
    assert_eq!(none.prompt_message.as_deref(), Some("No results"));
    // Deleting the first page hides its match.
    command(&mut editor, "match-case", 0);
    editor.input(submit("beta", false));
    command(&mut editor, "delete-pages", 0);
    let after = editor.input(submit("beta", false));
    assert_eq!(after.prompt_message.as_deref(), Some("1 of 1"));
    Ok(())
}

#[test]
fn go_to_page_reveals_the_whole_page() -> Result<(), String> {
    let (mut editor, _, _dir) = open(false)?;
    let goto = editor.input(params(
        Input::Submit {
            id: "goto".into(),
            text: " 3 ".into(),
            backwards: false,
        },
        Some(0),
    ));
    let region = goto.canvas.and_then(|update| update.reveal);
    assert!(region.is_some_and(|r| r.page == 2 && close(r.width, 200.0) && close(r.height, 100.0)));
    let wrong = editor.input(params(
        Input::Submit {
            id: "goto".into(),
            text: "7".into(),
            backwards: false,
        },
        Some(0),
    ));
    assert!(wrong.message.is_some());
    Ok(())
}

#[test]
fn page_tools_act_on_picked_pages_or_the_page_in_view() -> Result<(), String> {
    let (mut editor, _, _dir) = open(false)?;
    command(&mut editor, "move-down", 0);
    let order: Vec<u32> = editor.edits.pages().iter().map(|p| p.source).collect();
    assert_eq!(order, [1, 0, 2]);
    // ⌘-click picks pages; the picked pages are outlined.
    let pick = |editor: &mut PdfEditor, page: u32| {
        editor.input(params(
            Input::Pointer {
                action: PointerAction::Down,
                point: CanvasPoint {
                    page,
                    x: 1.0,
                    y: 1.0,
                },
                count: 1,
                modifiers: Modifiers {
                    platform: true,
                    ..Modifiers::default()
                },
            },
            Some(page),
        ))
    };
    pick(&mut editor, 0);
    let picked = pick(&mut editor, 2);
    assert_eq!(overlays(&picked).len(), 2);
    let refused = {
        pick(&mut editor, 1);
        command(&mut editor, "delete-pages", 0)
    };
    assert_eq!(
        refused.message.as_deref(),
        Some("A PDF needs at least one page")
    );
    pick(&mut editor, 1);
    let deleted = editor.input(params(
        Input::Key {
            key: "delete".into(),
            modifiers: Modifiers::default(),
        },
        Some(0),
    ));
    assert_eq!(deleted.changed, Changed::All);
    assert_eq!(editor.edits.pages().len(), 1);
    editor.input(params(Input::Undo, Some(0)));
    assert_eq!(editor.edits.pages().len(), 3);
    let undo_tool = editor.layout().toolbar.into_iter().find(|t| t.id == "redo");
    assert!(undo_tool.is_some_and(|tool| !tool.disabled));
    Ok(())
}

#[test]
fn highlights_are_picked_removed_and_saved_with_the_page_order() -> Result<(), String> {
    let (mut editor, saves, dir) = open(false)?;
    command(&mut editor, "color", 0);
    editor.input(pointer(PointerAction::Down, 0, 1.0, 2));
    command(&mut editor, "highlight", 0);
    let picked = editor.input(pointer(PointerAction::Down, 0, 12.0, 1));
    assert!(matches!(
        overlays(&picked).as_slice(),
        [Overlay::Rect {
            tone: Tone::Accent,
            filled: false,
            ..
        }]
    ));
    assert!(
        picked
            .layout
            .is_some_and(|layout| layout.toolbar.iter().any(|t| t.id == "remove-highlight"))
    );
    command(&mut editor, "rotate-left", 1);
    let written = editor.save(None)?;
    assert_eq!(written.dirty, Some(false));
    let save_as = dir.path().join("copy.pdf");
    editor.save(Some(&save_as.to_string_lossy()))?;
    assert!(save_as.exists());
    let saves = saves.borrow();
    let Some((pages, markup)) = saves.first() else {
        return Err("nothing saved".into());
    };
    assert_eq!(
        pages.get(1).map(|page| page.rotation),
        Some(Rotation::CounterClockwise)
    );
    assert_eq!(markup.len(), 1);
    assert_eq!(markup.first().map(|mark| mark.color), Some([124, 220, 112]));
    // Both saves write the same edits from the opened copy.
    assert_eq!(saves.get(1), saves.first());
    Ok(())
}

#[test]
fn recovery_records_edits_and_restore_replays_them() -> Result<(), String> {
    let (mut editor, _, _dir) = open(true)?;
    assert!(editor.layout().recovery_format.is_some());
    let rotated = command(&mut editor, "rotate-right", 2);
    let Some(RecoveryAction::Record { context }) = rotated.recovery else {
        return Err("no recovery record".into());
    };
    editor.input(pointer(PointerAction::Down, 0, 1.0, 2));
    let highlighted = command(&mut editor, "highlight", 0);
    let Some(RecoveryAction::Record { context: mark }) = highlighted.recovery else {
        return Err("no recovery record".into());
    };
    assert!(command(&mut editor, "find", 0).recovery.is_none());
    let (mut fresh, _, _other) = open(true)?;
    let step = |context: serde_json::Value| RestoreStep::Edit {
        params: params(Input::Command { id: String::new() }, None),
        context,
    };
    let layout = fresh.restore(RestoreParams {
        steps: vec![step(context), RestoreStep::Saved { path: None }, step(mark)],
    })?;
    assert!(layout.dirty);
    assert_eq!(page_sizes(&fresh), page_sizes(&editor));
    assert_eq!(fresh.edits.highlights(), editor.edits.highlights());
    let unknown = fresh.restore(RestoreParams {
        steps: vec![step(serde_json::json!({"edit": "explode"}))],
    });
    assert!(unknown.is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn saving_through_a_link_keeps_the_link_and_the_permissions()
-> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt as _;

    let (mut editor, _, dir) = open(false)?;
    let real = dir.path().join("doc.pdf");
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640))?;
    let link = dir.path().join("link.pdf");
    std::os::unix::fs::symlink(&real, &link)?;
    command(&mut editor, "rotate-right", 0);
    editor.save(Some(&link.to_string_lossy()))?;
    assert!(std::fs::symlink_metadata(&link)?.file_type().is_symlink());
    assert_eq!(std::fs::read(&real)?, b"%PDF saved");
    assert_eq!(
        std::fs::metadata(&real)?.permissions().mode() & 0o777,
        0o640
    );
    let fresh = dir.path().join("new.pdf");
    editor.save(Some(&fresh.to_string_lossy()))?;
    assert_eq!(
        std::fs::metadata(&fresh)?.permissions().mode() & 0o777,
        0o644
    );
    Ok(())
}

#[test]
fn saving_in_place_replaces_a_file_that_is_still_open() -> Result<(), Box<dyn std::error::Error>> {
    let (mut editor, _, dir) = open(false)?;
    let real = dir.path().join("doc.pdf");
    // The host's recovery journal keeps the original open while the document is edited.
    let journal = std::fs::File::open(&real)?;
    command(&mut editor, "rotate-right", 0);
    editor.save(None)?;
    assert_eq!(std::fs::read(&real)?, b"%PDF saved");
    drop(journal);
    Ok(())
}

#[test]
fn highlight_fails_instead_of_skipping_an_unreadable_page_in_the_selection() -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|error| error.to_string())?;
    let path = dir.path().join("doc.pdf");
    std::fs::write(&path, b"%PDF").map_err(|error| error.to_string())?;
    let engine = FakeEngine {
        fixture: Fixture {
            count: 3,
            unreadable: Some(1),
            ..Fixture::default()
        },
        saves: Saves::default(),
    };
    let mut editor = PdfEditor::open(&engine, &path, false)?;
    editor.selection = Some(crate::selection::Selection {
        anchor: crate::selection::TextPoint { page: 0, caret: 0 },
        head: crate::selection::TextPoint { page: 2, caret: 0 },
    });
    let effect = command(&mut editor, "highlight", 0);
    assert!(
        effect
            .message
            .as_deref()
            .is_some_and(|text| text.contains("broken text layer")),
        "the failure is reported"
    );
    assert!(effect.layout.is_none(), "nothing was applied");
    assert!(editor.edits.highlights().is_empty(), "no partial highlight");
    Ok(())
}
