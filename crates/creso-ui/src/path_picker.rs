//! The native dialogs that ask for existing files or folders.

use std::path::PathBuf;

use creso_kit::{App, PathPromptOptions, SharedString};
use tracing::warn;

/// Asks for one folder. `Ok(None)` when the user cancels, `Err` when the dialog cannot be shown.
pub(crate) fn pick_folder(
    title: &str,
    cx: &App,
) -> impl Future<Output = Result<Option<PathBuf>, String>> + use<> {
    let picked = pick(title.to_owned().into(), true, false, cx);
    async move { Ok(picked.await?.into_iter().next()) }
}

/// Asks for one file, with the same results as [`pick_folder`].
pub(crate) fn pick_file(
    title: &str,
    cx: &App,
) -> impl Future<Output = Result<Option<PathBuf>, String>> + use<> {
    let picked = pick(title.to_owned().into(), false, false, cx);
    async move { Ok(picked.await?.into_iter().next()) }
}

/// Asks for files. Empty when the user cancels.
pub(crate) fn pick_files(
    title: &str,
    cx: &App,
) -> impl Future<Output = Result<Vec<PathBuf>, String>> + use<> {
    pick(title.to_owned().into(), false, true, cx)
}

fn pick(
    title: SharedString,
    folders: bool,
    multiple: bool,
    cx: &App,
) -> impl Future<Output = Result<Vec<PathBuf>, String>> + use<> {
    let answer = cx.prompt_for_paths(PathPromptOptions {
        files: !folders,
        directories: folders,
        multiple,
        prompt: Some(title),
    });
    async move {
        match answer.await {
            Ok(Ok(paths)) => Ok(paths.unwrap_or_default()),
            // The app closed the dialog without an answer.
            Err(_) => Ok(Vec::new()),
            Ok(Err(err)) => {
                warn!(?err, "Native file dialog failed");
                Err(err.to_string())
            }
        }
    }
}
