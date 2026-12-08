//! Ranking for `@` file mentions in the agent composer.
//!
//! Works on the Quick Open index ([`ProjectFile`]s) the workspace already keeps: no second
//! project walk. Folders are derived from the indexed file paths.

#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

use crate::ProjectFile;

/// Whether a mention points at a file or a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MentionKind {
    /// A file.
    File,
    /// A folder.
    Folder,
}

/// One ranked entry of the `@` menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionMatch {
    /// Absolute path of the file or folder.
    pub path: PathBuf,
    /// Path shown in the menu: relative to the project root when inside it, with `/`
    /// separators; folders end in `/`.
    pub display: String,
    /// File or folder.
    pub kind: MentionKind,
}

/// Everything the `@` menu ranks.
#[derive(Debug, Clone, Copy)]
pub struct MentionSources<'a> {
    /// Project root of the index, if a project is open.
    pub root: Option<&'a Path>,
    /// The Quick Open file index.
    pub files: &'a [ProjectFile],
    /// Project folders from [`project_folders`].
    pub folders: &'a [String],
    /// Open and recently closed files, most recent first.
    pub recent: &'a [PathBuf],
}

/// Every folder that contains an indexed file, relative to the root, ending in `/`, sorted.
pub fn project_folders(files: &[ProjectFile]) -> Vec<String> {
    let mut folders = BTreeSet::new();
    for file in files {
        let path = file.relative_path.as_str();
        for (end, _) in path.match_indices('/') {
            if let Some(folder) = path.get(..=end) {
                folders.insert(folder);
            }
        }
    }
    folders.into_iter().map(ToOwned::to_owned).collect()
}

fn display_path(root: Option<&Path>, path: &Path) -> String {
    root.and_then(|root| path.strip_prefix(root).ok())
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// What the query matches for a recently used file: the path relative to the project root, or
/// only the file name outside the project (so its parent folders do not match).
fn recent_key<'a>(root: Option<&Path>, path: &'a Path) -> &'a Path {
    root.and_then(|root| path.strip_prefix(root).ok())
        .or_else(|| path.file_name().map(Path::new))
        .unwrap_or(path)
}

/// A candidate before it is turned into an owned [`MentionMatch`].
#[derive(Clone, Copy)]
enum Candidate<'a> {
    /// An open or recently closed file, also one the index leaves out (an ignored file or one
    /// outside the project). `rank` is its position in the recent list.
    Recent {
        path: &'a Path,
        key: &'a Path,
        rank: usize,
    },
    File(&'a ProjectFile),
    Folder(&'a str),
}

impl<'a> Candidate<'a> {
    /// The text matched against the query (borrowed when possible).
    fn text(self) -> Cow<'a, str> {
        match self {
            Self::Recent { key, .. } => key.to_string_lossy(),
            Self::File(file) => Cow::Borrowed(file.relative_path.as_str()),
            Self::Folder(folder) => Cow::Borrowed(folder),
        }
    }

    const fn recent_rank(self) -> usize {
        match self {
            Self::Recent { rank, .. } => rank,
            Self::File(_) | Self::Folder(_) => usize::MAX,
        }
    }

    fn into_match(self, root: Option<&Path>) -> MentionMatch {
        match self {
            Self::Recent { path, .. } => MentionMatch {
                path: path.to_path_buf(),
                display: display_path(root, path),
                kind: MentionKind::File,
            },
            Self::File(file) => MentionMatch {
                path: file.full_path.clone(),
                display: file.relative_path.clone(),
                kind: MentionKind::File,
            },
            Self::Folder(folder) => MentionMatch {
                path: root.map_or_else(
                    || PathBuf::from(folder.trim_end_matches('/')),
                    |root| root.join(folder.trim_end_matches('/')),
                ),
                display: folder.to_owned(),
                kind: MentionKind::Folder,
            },
        }
    }
}

/// Ranks files and folders for the `@` menu.
///
/// An empty query lists open and recently closed files first (most recent first), then the
/// indexed files in index order. A query fuzzy-matches the relative paths of files and folders
/// (recent files outside the project by their name); equal scores prefer recently used files,
/// then shorter paths.
pub fn rank_mentions(sources: &MentionSources<'_>, query: &str, limit: usize) -> Vec<MentionMatch> {
    let query = query.trim();
    if query.is_empty() {
        return recent_first(sources, limit);
    }
    let mut recent_rank: HashMap<&Path, usize> = HashMap::new();
    for path in sources.recent {
        let next = recent_rank.len();
        recent_rank.entry(path.as_path()).or_insert(next);
    }
    let recent = recent_rank.iter().map(|(path, rank)| Candidate::Recent {
        path,
        key: recent_key(sources.root, path),
        rank: *rank,
    });
    let candidates = recent
        .chain(sources.files.iter().map(Candidate::File))
        .chain(
            sources
                .folders
                .iter()
                .filter(|_| sources.root.is_some())
                .map(|folder| Candidate::Folder(folder)),
        );

    let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
    let pattern = Pattern::new(
        query,
        CaseMatching::Ignore,
        Normalization::Smart,
        AtomKind::Fuzzy,
    );
    let mut scratch = Vec::new();
    let mut scored: Vec<Scored<'_>> = candidates
        .filter_map(|candidate| {
            scratch.clear();
            let score =
                pattern.score(Utf32Str::new(&candidate.text(), &mut scratch), &mut matcher)?;
            // A recent file is already listed as `Recent`; only matches pay for the lookup.
            if let Candidate::File(file) = candidate
                && recent_rank.contains_key(file.full_path.as_path())
            {
                return None;
            }
            Some(Scored { score, candidate })
        })
        .collect();
    if scored.len() > limit {
        scored.select_nth_unstable_by(limit, Scored::order);
        scored.truncate(limit);
    }
    scored.sort_by(Scored::order);
    scored
        .into_iter()
        .map(|entry| entry.candidate.into_match(sources.root))
        .collect()
}

/// A matched candidate with its score.
struct Scored<'a> {
    score: u32,
    candidate: Candidate<'a>,
}

impl Scored<'_> {
    /// Higher scores first, then recently used files, then shorter and alphabetical paths.
    fn order(left: &Self, right: &Self) -> Ordering {
        let (left_text, right_text) = (left.candidate.text(), right.candidate.text());
        Reverse(left.score)
            .cmp(&Reverse(right.score))
            .then(
                left.candidate
                    .recent_rank()
                    .cmp(&right.candidate.recent_rank()),
            )
            .then(left_text.len().cmp(&right_text.len()))
            .then_with(|| left_text.cmp(&right_text))
    }
}

fn recent_first(sources: &MentionSources<'_>, limit: usize) -> Vec<MentionMatch> {
    let mut seen = HashSet::new();
    let mut matches: Vec<MentionMatch> = sources
        .recent
        .iter()
        .filter(|path| seen.insert(path.as_path()))
        .take(limit)
        .map(|path| MentionMatch {
            path: path.clone(),
            display: display_path(sources.root, path),
            kind: MentionKind::File,
        })
        .collect();
    let remaining = limit.saturating_sub(matches.len());
    matches.extend(
        sources
            .files
            .iter()
            .filter(|file| !seen.contains(file.full_path.as_path()))
            .take(remaining)
            .map(|file| Candidate::File(file).into_match(sources.root)),
    );
    matches
}
