//! Finds files of an open project for the `@` list of a phone, with the ranking of the menu here.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_kit::App;
use creso_projects::{MentionKind, MentionSources, ProjectFile, project_folders, rank_mentions};
use creso_remote::{FileMatchDto, FindFilesError, FindFilesReply};

use crate::chats::windows::ProjectFiles;

/// Most files a phone gets for one query.
const PHONE_FILE_LIMIT: usize = 30;

/// Answers with the best matches of the file list a window that shows `project` already has.
pub(super) fn find(project: &Path, query: String, reply: FindFilesReply, cx: &App) {
    let Some(known) = crate::chats::windows::project_files(project, cx) else {
        return reply.respond(Err(FindFilesError::NotOpen));
    };
    let ProjectFiles {
        root,
        files: Some(files),
        recent,
    } = known
    else {
        return reply.respond(Err(FindFilesError::Loading));
    };
    cx.background_executor()
        .spawn(async move {
            reply.respond_with(|| Ok(matches(&root, &files, recent, &query)));
        })
        .detach();
}

fn matches(
    root: &Path,
    files: &Arc<Vec<ProjectFile>>,
    mut recent: Vec<PathBuf>,
    query: &str,
) -> Vec<FileMatchDto> {
    // The menu here also offers open files of other folders. A phone only gets the project's.
    recent.retain(|path| {
        path.strip_prefix(root)
            .is_ok_and(|path| path != Path::new(""))
    });
    let sources = MentionSources {
        root: Some(root),
        files,
        folders: &project_folders(files),
        recent: &recent,
    };
    rank_mentions(&sources, query, PHONE_FILE_LIMIT)
        .into_iter()
        .map(|found| FileMatchDto {
            path: found.display.trim_end_matches('/').to_owned(),
            folder: found.kind == MentionKind::Folder,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_gets_a_limited_number_of_matches_from_inside_the_project() {
        let root = Path::new("/repo");
        let files = Arc::new(
            (0..100)
                .map(|at| format!("src/part{at}.rs"))
                .chain([String::from("docs/setup.md")])
                .map(|path| ProjectFile {
                    full_path: root.join(&path),
                    relative_path: path,
                    language: creso_core::LanguageId::Rust,
                })
                .collect(),
        );
        let recent = ["/repo/ignored/setup.log", "/home/me/setup.txt"].map(PathBuf::from);
        let find = |query| -> Vec<(String, bool)> {
            let found = matches(root, &files, recent.to_vec(), query).into_iter();
            found.map(|file| (file.path, file.folder)).collect()
        };
        assert_eq!(
            find("setup"),
            [
                (String::from("ignored/setup.log"), false),
                (String::from("docs/setup.md"), false),
            ]
        );
        assert_eq!(find("docs").first(), Some(&(String::from("docs"), true)));
        assert_eq!(find("part").len(), PHONE_FILE_LIMIT);
    }
}
