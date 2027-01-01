//! Sandboxed workspace setup for render-count scenarios.
#![expect(
    clippy::panic,
    reason = "test harness: a broken fixture or a baseline mismatch must fail the scenario"
)]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use creso_core::{AppConfig, AppMetadata, AppSession, EditorSession, WindowSession};
use creso_kit::{
    AnyWindowHandle, Entity, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase,
    point, px,
};
use tracing_subscriber::prelude::*;

use super::baseline::{self, Deviation};
use super::{Counts, RenderCounter, counts_since};
use crate::workspace::CresoWorkspace;

/// Set by `scripts/perf-check.sh` to the throwaway `HOME` the scenarios may write to.
const SANDBOX_ENV: &str = "CRESO_PERF_SANDBOX";

/// Lines in `src/long.rs`, enough to scroll for every scenario step.
const LONG_FILE_LINES: usize = 2_000;

/// Lines in `src/large.rs`: about 2.3 MB, over the large-file limits.
#[cfg(not(target_os = "linux"))]
const LARGE_FILE_LINES: usize = 40_000;

/// A booted workspace window that records renders.
pub(super) struct Harness {
    pub(super) window: AnyWindowHandle,
    counter: RenderCounter,
    _subscriber: tracing::subscriber::DefaultGuard,
}

/// Which files the workspace opens on boot.
#[derive(Clone, Copy)]
pub(super) enum OpenFile {
    /// A short Rust file.
    Main,
    Grid,
    /// A binary file, for the byte editor.
    #[cfg(not(target_os = "linux"))]
    Binary,
    /// A file with 5,000 rows for a grid that owns it.
    #[cfg(not(target_os = "linux"))]
    FileGrid,
    /// A long Rust file for scrolling.
    Long,
    /// A multi-megabyte Rust file, over the large-file limits (written only for this case).
    #[cfg(not(target_os = "linux"))]
    Large,
    /// Both files, with the short one active (a split needs a second tab).
    MainAndLong,
    /// The short Rust file in a window without a project (`cresoedit file.rs`).
    MainWithoutProject,
}

impl Harness {
    /// Creates a project for `scenario` in the sandbox, restores it in a workspace window, and
    /// waits until startup work has settled.
    ///
    /// # Panics
    ///
    /// Panics outside the sandbox `HOME` or when the fixture cannot be written.
    pub(super) fn boot(scenario: &str, open: OpenFile, cx: &TestAppContext) -> Self {
        Self::boot_with(scenario, open, |_| {}, cx)
    }

    /// Like [`Self::boot`], with `configure` applied to the saved config first.
    pub(super) fn boot_with(
        scenario: &str,
        open: OpenFile,
        configure: impl FnOnce(&mut AppConfig),
        cx: &TestAppContext,
    ) -> Self {
        Self::boot_with_config_text(scenario, open, configure, "", cx)
    }

    /// Like [`Self::boot_with`], with `extra` put in front of the saved `config.toml` as written
    /// (so its keys stay top-level), for values the typed config cannot hold (an unknown
    /// variant, a wrong type). Keys of `extra` must be ones the saved file leaves out.
    pub(super) fn boot_with_config_text(
        scenario: &str,
        open: OpenFile,
        configure: impl FnOnce(&mut AppConfig),
        extra: &str,
        cx: &TestAppContext,
    ) -> Self {
        Self::boot_inner(
            scenario,
            open,
            configure,
            extra,
            |_| EditorSession::default(),
            cx,
        )
    }

    /// Like [`Self::boot`], restoring the panes and file positions `editor` returns for the
    /// project folder.
    pub(super) fn boot_restoring(
        scenario: &str,
        open: OpenFile,
        editor: impl FnOnce(&Path) -> EditorSession,
        cx: &TestAppContext,
    ) -> Self {
        Self::boot_inner(scenario, open, |_| {}, "", editor, cx)
    }

    fn boot_inner(
        scenario: &str,
        open: OpenFile,
        configure: impl FnOnce(&mut AppConfig),
        extra: &str,
        editor: impl FnOnce(&Path) -> EditorSession,
        cx: &TestAppContext,
    ) -> Self {
        let home = sandbox_home();
        let project = write_project(&home.join("projects").join(scenario));
        let main = project.join("src/main.rs");
        let long = project.join("src/long.rs");
        let files = match open {
            OpenFile::Main => vec![main],
            OpenFile::Grid => {
                let path = project.join("data.csv");
                write(
                    &path,
                    &format!(
                        "name,value\n{}{},two\n{}",
                        "one,two\n".repeat(10),
                        "ü".repeat(1024),
                        "one,two\n".repeat(5000)
                    ),
                );
                vec![path]
            }
            #[cfg(not(target_os = "linux"))]
            OpenFile::Binary => {
                let path = project.join("data.bin");
                write_bytes(&path, &binary_bytes());
                vec![path]
            }
            #[cfg(not(target_os = "linux"))]
            OpenFile::FileGrid => {
                let path = project.join(GRID_FILE);
                write_grid_file(&path);
                vec![path]
            }
            OpenFile::Long => vec![long],
            #[cfg(not(target_os = "linux"))]
            OpenFile::Large => {
                let large = project.join("src/large.rs");
                write(&large, &numbered_functions(LARGE_FILE_LINES));
                vec![large]
            }
            OpenFile::MainAndLong => vec![main, long],
            OpenFile::MainWithoutProject => vec![main],
        };
        let editor = editor(&project);
        forget_projects();
        let project_path = (!matches!(open, OpenFile::MainWithoutProject)).then_some(&*project);
        write_user_files(project_path, &files, editor, configure);
        if !extra.is_empty() {
            prepend_to_config(extra);
        }

        let counter = RenderCounter::default();
        let subscriber =
            tracing::subscriber::set_default(tracing_subscriber::registry().with(counter.clone()));
        cx.update(|cx| {
            creso_kit::init(cx);
            crate::ui_scale::init(cx);
            creso_kit::component::set_locale("en");
            crate::app_state::bootstrap(
                AppMetadata::current(),
                creso_core::AppConfig::load_default_or_default(),
                false,
                cx,
            )
            .detach();
        });
        cx.run_until_parked();
        let window = match cx.windows().as_slice() {
            [window] => *window,
            windows => panic!("expected one workspace window, got {}", windows.len()),
        };
        Self {
            window,
            counter,
            _subscriber: subscriber,
        }
    }

    /// Runs `steps` and returns the renders they caused.
    pub(super) fn measure(
        &self,
        cx: &mut TestAppContext,
        steps: impl FnOnce(&mut TestAppContext, AnyWindowHandle),
    ) -> Counts {
        cx.run_until_parked();
        let before = self.counter.snapshot();
        steps(cx, self.window);
        cx.run_until_parked();
        counts_since(&before, &self.counter.snapshot())
    }

    /// Reads the workspace shown in the window.
    pub(super) fn read_workspace<R>(
        &self,
        cx: &TestAppContext,
        read: impl FnOnce(&CresoWorkspace, &creso_kit::App) -> R,
    ) -> R {
        let workspace = self.workspace(cx);
        cx.read(|cx| read(workspace.read(cx), cx))
    }

    /// Reads the workspace together with its window, for focus checks.
    pub(super) fn read_window<R>(
        &self,
        cx: &TestAppContext,
        read: impl FnOnce(&CresoWorkspace, &creso_kit::Window, &creso_kit::App) -> R,
    ) -> R {
        let workspace = self.workspace(cx);
        let result = cx.update(|cx| {
            self.window
                .update(cx, |_, window, cx| read(workspace.read(cx), window, cx))
        });
        result.unwrap_or_else(|_| panic!("the workspace window closed"))
    }

    /// Whether an in-app dialog (`ConfirmDialog`) is open in the window.
    pub(super) fn has_dialog(&self, cx: &TestAppContext) -> bool {
        use creso_kit::component::WindowExt as _;
        let mut window_cx = creso_kit::VisualTestContext::from_window(self.window, cx);
        window_cx.update(creso_kit::Window::has_active_dialog)
    }

    /// Clicks the open dialog's button labeled `label`, like a person answering it.
    pub(super) fn answer_dialog(&self, cx: &TestAppContext, label: &str) {
        // `debug_bounds` takes a `'static` selector; a few bytes per answered dialog in a test.
        self.click(cx, format!("confirm-dialog-{label}").leak());
    }

    /// Clicks the element with this `debug_selector`.
    pub(super) fn click(&self, cx: &TestAppContext, selector: &'static str) {
        let mut window_cx = creso_kit::VisualTestContext::from_window(self.window, cx);
        window_cx.update(|window, _| window.refresh());
        window_cx.run_until_parked();
        let Some(bounds) = window_cx.debug_bounds(selector) else {
            panic!("the window shows no {selector}");
        };
        window_cx.simulate_click(bounds.center(), creso_kit::Modifiers::default());
        window_cx.run_until_parked();
    }

    /// Runs `update` on the workspace with its window.
    pub(super) fn update_workspace(
        &self,
        cx: &TestAppContext,
        update: impl FnOnce(
            &mut CresoWorkspace,
            &mut creso_kit::Window,
            &mut creso_kit::Context<'_, CresoWorkspace>,
        ),
    ) {
        let workspace = self.workspace(cx);
        let updated = cx.update(|cx| {
            self.window.update(cx, |_, window, cx| {
                workspace.update(cx, |workspace, cx| update(workspace, window, cx));
            })
        });
        assert!(updated.is_ok(), "the workspace window closed");
        cx.run_until_parked();
    }

    /// Moves keyboard focus back to the active editor.
    pub(super) fn focus_editor(&self, cx: &TestAppContext) {
        let workspace = self.workspace(cx);
        let focused = cx.update(|cx| {
            self.window.update(cx, |_, window, cx| {
                workspace.update(cx, |workspace, cx| {
                    workspace.focus_active_editor(window, cx);
                });
            })
        });
        assert!(focused.is_ok(), "the workspace window closed");
        cx.run_until_parked();
    }

    fn workspace(&self, cx: &TestAppContext) -> Entity<CresoWorkspace> {
        let workspace = cx.update(|cx| {
            self.window.update(cx, |_, window, cx| {
                creso_kit::base::Root::read(window, cx)
                    .view()
                    .clone()
                    .downcast::<CresoWorkspace>()
                    .ok()
            })
        });
        workspace
            .ok()
            .flatten()
            .unwrap_or_else(|| panic!("window does not show a CresoWorkspace"))
    }

    /// Whether the focused editor has a bracket pair colorizer attached.
    pub(super) fn focused_editor_has_bracket_colors(&self, cx: &TestAppContext) -> bool {
        self.read_workspace(cx, |workspace, _| {
            workspace
                .active_focused_doc_id()
                .and_then(|id| workspace.editors.get(&id))
                .is_some_and(|slot| {
                    let colorizer = slot.bracket_colors.take();
                    let attached = colorizer.is_some();
                    slot.bracket_colors.set(colorizer);
                    attached
                })
        })
    }

    /// Runs `edit` on the focused editor's state.
    pub(super) fn update_focused_editor(
        &self,
        cx: &TestAppContext,
        edit: impl FnOnce(
            &mut creso_kit::component::input::EditorState,
            &mut creso_kit::Window,
            &mut creso_kit::Context<'_, creso_kit::component::input::EditorState>,
        ),
    ) {
        let workspace = self.workspace(cx);
        let updated = cx.update(|cx| {
            self.window.update(cx, |_, window, cx| {
                let editor = workspace
                    .read(cx)
                    .active_focused_doc_id()
                    .and_then(|id| workspace.read(cx).editors.get(&id))
                    .map(|slot| slot.state.clone());
                editor.map(|editor| editor.update(cx, |state, cx| edit(state, window, cx)))
            })
        });
        assert!(
            matches!(updated, Ok(Some(()))),
            "no focused editor to update"
        );
        cx.run_until_parked();
    }

    /// Opens the project's `file` as a canvas tab of fake `pages`, focused, and lets its first
    /// tiles arrive.
    pub(super) fn open_fake_canvas(
        &self,
        scenario: &str,
        file: &str,
        pages: Vec<creso_extensions::editors::PageSize>,
        cx: &TestAppContext,
    ) {
        let path = sandbox_home().join("projects").join(scenario).join(file);
        self.update_workspace(cx, |workspace, window, cx| {
            crate::workspace::custom_editor::workspace::open_fake_canvas_for_perf(
                workspace, path, pages, window, cx,
            );
        });
        cx.run_until_parked();
    }

    /// Text of the focused editor.
    pub(super) fn focused_text(&self, cx: &TestAppContext) -> String {
        self.read_workspace(cx, |workspace, cx| {
            workspace
                .active_focused_doc_id()
                .and_then(|id| workspace.editors.get(&id))
                .map_or_else(String::new, |slot| slot.state.read(cx).text().to_string())
        })
    }
}

/// A step of a trackpad swipe at `position` that scrolls down by `distance`, fingers still down.
///
/// After a plain wheel event GPUI holds hover still for 100 ms of real time, so a frame that a
/// busy machine draws later renders the views under the pointer once more. A swipe holds hover
/// until the fingers lift, which keeps the counts independent of the clock.
pub(super) fn swipe(position: Point<Pixels>, distance: f32) -> ScrollEvent {
    ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-distance))),
        touch_phase: TouchPhase::Started,
        ..ScrollEvent::default()
    }
}

/// Checks that no view rendered more often than in the baseline of `scenario`, for a variation of
/// it that must stay free. Records nothing: a baseline of its own would let it cost something.
///
/// # Panics
///
/// Panics with a report when a view rendered more often.
pub(super) fn check_no_more_than(scenario: &str, counts: &Counts) {
    if baseline::update_requested() {
        return;
    }
    let expected = baseline::load(&baseline::baseline_path())
        .unwrap_or_else(|err| panic!("could not read the render baseline: {err}"))
        .remove(scenario)
        .unwrap_or_default();
    let mut deviations = baseline::compare(&expected, counts);
    deviations.retain(Deviation::is_regression);
    assert!(
        deviations.is_empty(),
        "{}",
        baseline::report(scenario, &deviations)
    );
}

/// Compares `counts` with the baseline for `scenario`, or records them in update mode.
///
/// # Panics
///
/// Panics with a report when the counts differ from the baseline.
pub(super) fn check(scenario: &str, counts: &Counts) {
    let path = baseline::baseline_path();
    if baseline::update_requested() {
        if let Err(err) = baseline::store(&path, scenario, counts) {
            panic!("could not update the render baseline: {err}");
        }
        return;
    }
    let expected = baseline::load(&path)
        .unwrap_or_else(|err| panic!("could not read the render baseline: {err}"))
        .remove(scenario)
        .unwrap_or_default();
    let deviations: Vec<Deviation> = baseline::compare(&expected, counts);
    assert!(
        deviations.is_empty(),
        "{}",
        baseline::report(scenario, &deviations)
    );
}

/// Returns the sandbox `HOME`, refusing to run against a real user profile.
///
/// `HOME` alone does not say where the app writes: on Linux its folders follow the XDG
/// variables first. So every folder the app resolves must lie in the sandbox too.
pub(super) fn sandbox_home() -> PathBuf {
    assert!(
        creso_agents::cli_search_disabled(),
        "render scenarios must not start this machine's agent CLIs; run them with \
         ./scripts/perf-check.sh"
    );
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let sandbox = std::env::var_os(SANDBOX_ENV).map(PathBuf::from);
    let app_dirs = [
        creso_core::paths::app_support_dir(),
        creso_core::paths::app_data_dir(),
        creso_core::paths::app_state_dir(),
        creso_core::paths::runtime_dir(),
    ];
    match (home, sandbox) {
        (Some(home), Some(sandbox)) if home == sandbox && all_inside(&app_dirs, &sandbox) => home,
        _ => panic!(
            "render scenarios write CresoEdit config files; run them with ./scripts/perf-check.sh"
        ),
    }
}

/// Whether every one of `dirs` lies in `sandbox`.
fn all_inside(dirs: &[PathBuf], sandbox: &Path) -> bool {
    dirs.iter().all(|dir| dir.starts_with(sandbox))
}

/// Writes a small committed Git project and returns its path.
fn write_project(project: &Path) -> PathBuf {
    let src = project.join("src");
    std::fs::create_dir_all(&src).unwrap_or_else(|err| panic!("{}: {err}", src.display()));
    write(&src.join("main.rs"), MAIN_RS);
    write(&src.join("long.rs"), &numbered_functions(LONG_FILE_LINES));
    write(&project.join("README.md"), "# Perf fixture\n");
    // Its icon is loaded with the file tree. Otherwise it arrives while a scenario opens one.
    write(&project.join("first.env"), "A=1\n");
    write(
        &project.join("paper.pdf"),
        "%PDF-1.7\n% replaced by a fake canvas\n",
    );
    write(
        &project.join("picture.ppm"),
        "P3\n% replaced by a fake canvas\n",
    );
    // Git reads a file again and writes the index with every status while both are from the same
    // second. That would depend on how fast a scenario boots.
    for name in [
        "src/main.rs",
        "src/long.rs",
        "README.md",
        "first.env",
        "paper.pdf",
        "picture.ppm",
    ] {
        make_older(&project.join(name));
    }
    git(project, &["init", "--quiet", "--initial-branch=main"]);
    git(project, &["add", "."]);
    git(project, &["commit", "--quiet", "--message", "Fixture"]);
    project.to_path_buf()
}

/// Dates a file one minute back.
fn make_older(path: &Path) {
    let modified = SystemTime::now() - Duration::from_secs(60);
    let file = std::fs::File::options().write(true).open(path);
    file.and_then(|file| file.set_modified(modified))
        .unwrap_or_else(|err| panic!("{}: {err}", path.display()));
}

/// Writes config and session files so the app restores `files` in `project` on boot, with the
/// first one active.
fn write_user_files(
    project: Option<&Path>,
    files: &[PathBuf],
    editor: EditorSession,
    configure: impl FnOnce(&mut AppConfig),
) {
    let mut config = AppConfig {
        onboarding_completed: true,
        sidebar_visible: true,
        agent_dock_visible: true,
        // Scenarios that measure the minimap turn it on in `configure`.
        minimap: false,
        // Never update the CLIs of the machine the scenarios run on.
        auto_update_agent_clis: false,
        // Nor download language packs for the files they open.
        suggest_language_packs: false,
        ..AppConfig::default()
    };
    configure(&mut config);
    config
        .save_default()
        .unwrap_or_else(|err| panic!("config: {err}"));
    let session = AppSession {
        windows: vec![WindowSession {
            project_path: project.map(Path::to_path_buf),
            open_files: files.to_vec(),
            active_file: files.first().cloned(),
            editor,
            ..WindowSession::default()
        }],
        ..AppSession::default()
    };
    session
        .save_default()
        .unwrap_or_else(|err| panic!("session: {err}"));
}

/// Removes the project list. Scenarios of one process share the sandbox, and which ones do depends on
/// the number of cores, so a list with the projects of the ones before would differ per machine.
fn forget_projects() {
    let path = creso_projects::ProjectStore::default_store_path();
    if let Err(err) = std::fs::remove_file(&path) {
        assert_eq!(
            err.kind(),
            std::io::ErrorKind::NotFound,
            "{}: {err}",
            path.display()
        );
    }
}

fn prepend_to_config(extra: &str) {
    let path = AppConfig::default_config_path();
    #[expect(clippy::disallowed_methods, reason = "test setup in the sandbox HOME")]
    let written = std::fs::read_to_string(&path)
        .and_then(|saved| std::fs::write(&path, format!("{extra}\n{saved}")));
    written.unwrap_or_else(|err| panic!("config: {err}"));
}

fn git(project: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args([
            "-c",
            "user.name=Perf",
            "-c",
            "user.email=perf@example.invalid",
        ])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(project)
        .status()
        .unwrap_or_else(|err| panic!("git {args:?}: {err}"));
    assert!(status.success(), "git {args:?} failed");
}

/// Name of the file [`OpenFile::FileGrid`] opens.
#[cfg(not(target_os = "linux"))]
pub(super) const GRID_FILE: &str = "settings.env";

/// 5,000 variables.
#[cfg(not(target_os = "linux"))]
pub(super) fn write_grid_file(path: &Path) {
    let mut text = String::new();
    for row in 0..5_000 {
        let _ = writeln!(text, "ITEM_{row}=value {row}");
    }
    write(path, &text);
}

/// 256 KiB that start with a NUL byte, so CresoEdit takes the file for binary.
#[cfg(not(target_os = "linux"))]
fn binary_bytes() -> Vec<u8> {
    (0..262_144_u32)
        .map(|i| u8::try_from(i.wrapping_mul(31) % 251).unwrap_or(0))
        .collect()
}

#[cfg(not(target_os = "linux"))]
fn write_bytes(path: &Path, bytes: &[u8]) {
    std::fs::write(path, bytes).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
}

fn write(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
}

/// `lines` one-line Rust functions, `item_0` to `item_{lines - 1}`.
fn numbered_functions(lines: usize) -> String {
    let mut text = String::new();
    for line in 0..lines {
        let _ = writeln!(
            text,
            "pub fn item_{line}(value: u32) -> u32 {{ value + {line} }}"
        );
    }
    text
}

const MAIN_RS: &str = "use std::collections::HashMap;

/// Counts words in a sentence.
fn count_words(text: &str) -> HashMap<&str, usize> {
    let mut counts = HashMap::new();
    for word in text.split_whitespace() {
        *counts.entry(word).or_insert(0) += 1;
    }
    counts
}

fn main() {
    let counts = count_words(\"the quick brown fox jumps over the lazy dog\");
    let total: usize = counts.values().sum();
    assert_eq!(total, 9);
}
";
