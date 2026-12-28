//! Snippet files, loaded the first time completion asks for them.
//!
//! Nothing is read before the first completion request. The load runs on the
//! background executor; requests made while it runs wait for it through a
//! channel. Saving a snippet file or a watcher event for one drops the cache,
//! so the next request loads again.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use creso_core::LanguageId;
use creso_core::snippets::{
    Snippet, is_snippet_file, load_project_snippets, load_user_snippets, merge_snippets,
    user_snippets_dir,
};
use creso_kit::{App, Task};
use tracing::{debug, warn};

/// Shared snippet cache of one workspace.
pub(crate) type SnippetLibraryHandle = Rc<RefCell<SnippetLibrary>>;

/// What a completion request needs snippets for.
pub(crate) struct SnippetQuery {
    /// Language of the document being completed.
    pub(crate) language: LanguageId,
    /// Project root whose `.vscode` snippets apply.
    pub(crate) project_root: Option<PathBuf>,
}

/// Snippets that are ready, or a channel that delivers them once loaded.
pub(crate) enum SnippetFetch {
    Ready(Arc<[Snippet]>),
    Wait(async_channel::Receiver<Arc<[Snippet]>>),
}

impl SnippetFetch {
    /// Resolves to the loaded snippets (empty if the load was dropped).
    pub(crate) async fn snippets(self) -> Arc<[Snippet]> {
        match self {
            Self::Ready(snippets) => snippets,
            Self::Wait(receiver) => receiver.recv().await.unwrap_or_else(|_| Arc::from([])),
        }
    }
}

#[derive(Default)]
enum LibraryState {
    #[default]
    Unloaded,
    Loading {
        root: Option<PathBuf>,
        waiters: Vec<async_channel::Sender<Arc<[Snippet]>>>,
        _task: Task<()>,
    },
    Loaded {
        root: Option<PathBuf>,
        snippets: Arc<[Snippet]>,
    },
}

/// Lazily loaded user and project snippets.
#[derive(Default)]
pub(crate) struct SnippetLibrary {
    state: LibraryState,
    generation: u64,
}

impl SnippetLibrary {
    /// Drops the cache; the next request loads the files again.
    pub(crate) fn invalidate(&mut self) {
        if !matches!(self.state, LibraryState::Unloaded) {
            debug!("Snippet cache invalidated");
            self.state = LibraryState::Unloaded;
        }
    }

    /// Drops the cache when one of `paths` is a snippet file.
    pub(crate) fn invalidate_for_paths<'a>(&mut self, paths: impl IntoIterator<Item = &'a Path>) {
        if matches!(self.state, LibraryState::Unloaded) {
            return;
        }
        let user_dir = user_snippets_dir();
        if paths
            .into_iter()
            .any(|path| is_snippet_file(path, &user_dir))
        {
            self.invalidate();
        }
    }

    /// Applies a project watcher batch: a rescan or a changed snippet file
    /// drops the cache.
    pub(crate) fn note_changes(&mut self, changed: &creso_projects::ChangedPaths) {
        if changed.needs_rescan() {
            self.invalidate();
        } else {
            self.invalidate_for_paths(changed.paths().iter().map(PathBuf::as_path));
        }
    }

    fn finish(&mut self, generation: u64, snippets: Arc<[Snippet]>) {
        if generation != self.generation {
            return;
        }
        let state = std::mem::take(&mut self.state);
        if let LibraryState::Loading { root, waiters, .. } = state {
            for waiter in waiters {
                let _ = waiter.try_send(Arc::clone(&snippets));
            }
            self.state = LibraryState::Loaded { root, snippets };
        } else {
            self.state = state;
        }
    }
}

/// Returns the snippets for `root`, starting the load on first use.
pub(crate) fn fetch_snippets(
    library: &SnippetLibraryHandle,
    root: Option<PathBuf>,
    cx: &App,
) -> SnippetFetch {
    let mut guard = library.borrow_mut();
    match &mut guard.state {
        LibraryState::Loaded {
            root: loaded_root,
            snippets,
        } if *loaded_root == root => return SnippetFetch::Ready(Arc::clone(snippets)),
        LibraryState::Loading {
            root: loading_root,
            waiters,
            ..
        } if *loading_root == root => {
            let (sender, receiver) = async_channel::bounded(1);
            waiters.push(sender);
            return SnippetFetch::Wait(receiver);
        }
        _ => {}
    }

    guard.generation += 1;
    let generation = guard.generation;
    let weak: Weak<RefCell<SnippetLibrary>> = Rc::downgrade(library);
    let load_root = root.clone();
    let task = cx.spawn(async move |cx| {
        let snippets = cx
            .background_executor()
            .spawn(async move { load_snippets(load_root.as_deref()) })
            .await;
        if let Some(library) = weak.upgrade() {
            library.borrow_mut().finish(generation, snippets);
        }
    });
    let (sender, receiver) = async_channel::bounded(1);
    guard.state = LibraryState::Loading {
        root,
        waiters: vec![sender],
        _task: task,
    };
    SnippetFetch::Wait(receiver)
}

/// Reads user and project snippet files (blocking; background executor only).
fn load_snippets(project_root: Option<&Path>) -> Arc<[Snippet]> {
    let user = load_user_snippets(&user_snippets_dir());
    let project = project_root.map_or_default(load_project_snippets);
    for error in user.errors.iter().chain(&project.errors) {
        warn!(%error, "Skipped snippet entry");
    }
    let merged = merge_snippets(project.snippets, user.snippets);
    debug!(count = merged.len(), "Loaded snippets");
    merged.into()
}

/// Language and project root for snippet completion in `doc_id`; `None` when
/// snippets are turned off.
pub(crate) fn snippet_query(
    workspace: &crate::workspace::CresoWorkspace,
    doc_id: creso_core::DocumentId,
) -> Option<SnippetQuery> {
    if !workspace.config.snippets {
        return None;
    }
    let language = workspace.tabs.document(doc_id)?.language();
    let project_root = workspace.explorer.root_path().map(Path::to_path_buf);
    Some(SnippetQuery {
        language,
        project_root,
    })
}
