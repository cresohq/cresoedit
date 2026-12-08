use std::collections::HashSet;
use std::path::{Path, PathBuf};

use creso_core::LanguageId;
use proptest::prelude::*;

use super::{MentionKind, MentionMatch, MentionSources, project_folders, rank_mentions};
use crate::ProjectFile;

fn files(paths: &[&str]) -> Vec<ProjectFile> {
    paths
        .iter()
        .map(|rel| ProjectFile {
            full_path: PathBuf::from("/repo").join(rel),
            relative_path: (*rel).to_owned(),
            language: LanguageId::PlainText,
        })
        .collect()
}

fn shown(matches: &[MentionMatch]) -> Vec<&str> {
    matches.iter().map(|entry| entry.display.as_str()).collect()
}

const PATHS: [&str; 5] = [
    "Cargo.toml",
    "README.md",
    "src/main.rs",
    "src/agent/menu.rs",
    "docs/menu.md",
];

#[test]
fn derives_every_folder_once_with_a_trailing_slash() {
    assert_eq!(
        project_folders(&files(&PATHS)),
        ["docs/", "src/", "src/agent/"]
    );
    assert_eq!(project_folders(&files(&["top.rs"])), Vec::<String>::new());
}

#[test]
fn empty_query_lists_recent_files_first_then_the_index() {
    let index = files(&PATHS);
    let recent = [
        PathBuf::from("/repo/src/agent/menu.rs"),
        PathBuf::from("/elsewhere/notes.txt"),
        PathBuf::from("/repo/src/agent/menu.rs"),
    ];
    let sources = MentionSources {
        root: Some(Path::new("/repo")),
        files: &index,
        folders: &[],
        recent: &recent,
    };
    let matches = rank_mentions(&sources, "  ", 4);
    assert_eq!(
        shown(&matches),
        [
            "src/agent/menu.rs",
            "/elsewhere/notes.txt",
            "Cargo.toml",
            "README.md"
        ]
    );
    assert_eq!(
        matches.first().map(|entry| entry.path.as_path()),
        Some(Path::new("/repo/src/agent/menu.rs"))
    );
    assert_eq!(rank_mentions(&sources, "", 1).len(), 1);
}

#[test]
fn query_matches_files_and_folders_by_relative_path() {
    let index = files(&PATHS);
    let folders = project_folders(&index);
    let sources = MentionSources {
        root: Some(Path::new("/repo")),
        files: &index,
        folders: &folders,
        recent: &[],
    };
    let matches = rank_mentions(&sources, "agent", 10);
    assert_eq!(
        matches.first(),
        Some(&MentionMatch {
            path: PathBuf::from("/repo/src/agent"),
            display: String::from("src/agent/"),
            kind: MentionKind::Folder,
        })
    );
    assert!(shown(&matches).contains(&"src/agent/menu.rs"));
    assert_eq!(rank_mentions(&sources, "zzzz", 10), Vec::new());
    assert_eq!(
        shown(&rank_mentions(&sources, "README", 10)).first(),
        Some(&"README.md")
    );
}

#[test]
fn recent_files_win_ties_and_outside_files_are_searchable() {
    let index = files(&["a/menu.rs", "b/menu.rs"]);
    let recent = [
        PathBuf::from("/repo/b/menu.rs"),
        PathBuf::from("/tmp/menu-notes.md"),
    ];
    let sources = MentionSources {
        root: Some(Path::new("/repo")),
        files: &index,
        folders: &[],
        recent: &recent,
    };
    let matches = rank_mentions(&sources, "menu.rs", 10);
    assert_eq!(shown(&matches), ["b/menu.rs", "a/menu.rs"]);
    let notes = rank_mentions(&sources, "notes", 10);
    assert_eq!(shown(&notes), ["/tmp/menu-notes.md"]);
    // Files outside the project match by name, not through their folders.
    assert_eq!(rank_mentions(&sources, "tmp", 10), Vec::new());
}

#[test]
fn open_files_the_index_leaves_out_stay_searchable() {
    let index = files(&["src/main.rs"]);
    let recent = [PathBuf::from("/repo/target/build.log")];
    let sources = MentionSources {
        root: Some(Path::new("/repo")),
        files: &index,
        folders: &[],
        recent: &recent,
    };
    assert_eq!(
        shown(&rank_mentions(&sources, "build", 10)),
        ["target/build.log"]
    );
}

#[test]
fn without_a_project_only_recent_files_are_offered() {
    let recent = [PathBuf::from("/tmp/scratch.rs")];
    let folders = [String::from("src/")];
    let sources = MentionSources {
        root: None,
        files: &[],
        folders: &folders,
        recent: &recent,
    };
    assert_eq!(shown(&rank_mentions(&sources, "", 5)), ["/tmp/scratch.rs"]);
    assert_eq!(shown(&rank_mentions(&sources, "s", 5)), ["/tmp/scratch.rs"]);
}

proptest! {
    #[test]
    fn results_respect_the_limit_and_never_repeat(
        query in "[a-z./]{0,4}",
        limit in 0_usize..8,
        recent_picks in proptest::collection::vec(0_usize..5, 0..6),
    ) {
        let index = files(&PATHS);
        let folders = project_folders(&index);
        let recent: Vec<PathBuf> = recent_picks
            .iter()
            .filter_map(|pick| index.get(*pick).map(|file| file.full_path.clone()))
            .collect();
        let sources = MentionSources {
            root: Some(Path::new("/repo")),
            files: &index,
            folders: &folders,
            recent: &recent,
        };
        let matches = rank_mentions(&sources, &query, limit);
        prop_assert!(matches.len() <= limit);
        let unique: HashSet<&Path> = matches.iter().map(|entry| entry.path.as_path()).collect();
        prop_assert_eq!(unique.len(), matches.len());
    }
}
