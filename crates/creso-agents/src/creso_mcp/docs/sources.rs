//! The embedded documentation files and how they are prepared for agents that work outside the
//! CresoEdit repository: relative links become GitHub links, and only the developer part of
//! `extensions/README.md` is kept.

use super::DocTopic;

/// The CresoEdit repository on GitHub, the base of rewritten links.
pub const REPOSITORY_URL: &str = "https://github.com/cresohq/cresoedit";

/// Git ref the rewritten links point at: the release tag of this build, or `main` for debug
/// builds, so the linked files match the documented features.
pub const GIT_REF: &str = if cfg!(debug_assertions) {
    "main"
} else {
    concat!("v", env!("CARGO_PKG_VERSION"))
};

/// Keeps a file from one heading to its end, under a new title.
#[derive(Debug, Clone, Copy)]
pub struct Excerpt {
    /// Title line text (without `# `) of the embedded part.
    pub title: &'static str,
    /// Heading line (with its `#`s) the embedded part starts at.
    pub from: &'static str,
}

/// One embedded Markdown file as it is in the repository.
#[derive(Debug, Clone, Copy)]
pub struct DocSource {
    /// Topic id agents pass to `get_doc`, for example `settings`.
    pub id: &'static str,
    /// Path of the file in the repository; relative links are resolved against it.
    pub path: &'static str,
    /// Markdown text of the file.
    pub markdown: &'static str,
    /// Part of the file to embed; `None` embeds the whole file.
    pub excerpt: Option<Excerpt>,
}

macro_rules! user_topic {
    ($id:literal) => {
        DocSource {
            id: $id,
            path: concat!("docs/user/", $id, ".md"),
            markdown: include_str!(concat!("../../../../../docs/user/", $id, ".md")),
            excerpt: None,
        }
    };
}

/// Every documentation topic, in reading order: the user documentation, then the extension
/// developer guide.
pub const SOURCES: &[DocSource] = &[
    user_topic!("getting-started"),
    user_topic!("settings"),
    user_topic!("themes"),
    user_topic!("keyboard-shortcuts"),
    user_topic!("agents"),
    user_topic!("cli"),
    user_topic!("creso-pilot"),
    user_topic!("routines-and-tasks"),
    user_topic!("extensions"),
    user_topic!("git-and-github"),
    user_topic!("local-history"),
    user_topic!("remote-companion"),
    user_topic!("ssh-projects"),
    user_topic!("speech-input"),
    user_topic!("updates"),
    DocSource {
        id: "extension-api",
        path: "docs/extension-api.md",
        markdown: include_str!("../../../../../docs/extension-api.md"),
        excerpt: None,
    },
    DocSource {
        id: "extension-wasm",
        path: "extensions/README.md",
        markdown: include_str!("../../../../../extensions/README.md"),
        excerpt: Some(Excerpt {
            title: "Develop local providers and WebAssembly extensions, and publish to the catalog",
            from: "## Develop local document providers",
        }),
    },
];

impl DocSource {
    /// The Markdown agents read: the embedded part with every relative link pointing at
    /// `git_ref` on GitHub.
    pub fn prepare(&self, git_ref: &str) -> String {
        let base = self.path.rsplit_once('/').map_or("", |(dir, _)| dir);
        self.excerpt.map_or_else(
            || resolve_links(self.markdown, base, git_ref),
            |excerpt| {
                let part = find_line(self.markdown, excerpt.from)
                    .and_then(|start| self.markdown.get(start..))
                    .unwrap_or(self.markdown);
                format!(
                    "# {}\n\n{}",
                    excerpt.title,
                    resolve_links(part, base, git_ref)
                )
            },
        )
    }
}

/// Byte offset of the line that is exactly `line`.
fn find_line(markdown: &str, line: &str) -> Option<usize> {
    let mut offset = 0;
    for candidate in markdown.split_inclusive('\n') {
        if candidate.trim_end() == line {
            return Some(offset);
        }
        offset += candidate.len();
    }
    None
}

/// `markdown` with every relative link target outside code fences turned into a GitHub link.
/// `base` is the repository directory of the file.
pub(super) fn resolve_links(markdown: &str, base: &str, git_ref: &str) -> String {
    let mut out = String::with_capacity(markdown.len() + markdown.len() / 8);
    let mut in_fence = false;
    for line in markdown.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            out.push_str(line);
        } else if in_fence {
            out.push_str(line);
        } else {
            resolve_line(line, base, git_ref, &mut out);
        }
    }
    out
}

fn resolve_line(line: &str, base: &str, git_ref: &str, out: &mut String) {
    let mut rest = line;
    while let Some(open) = rest.find("](") {
        let (before, after) = rest.split_at(open + 2);
        out.push_str(before);
        let end = after
            .find(|c: char| c == ')' || c.is_whitespace())
            .unwrap_or(after.len());
        let (target, tail) = after.split_at(end);
        match github_url(target, base, git_ref) {
            Some(url) => out.push_str(&url),
            None => out.push_str(target),
        }
        rest = tail;
    }
    out.push_str(rest);
}

/// The GitHub URL of a relative link `target`, or `None` when it is absolute, an in-page
/// anchor, or leaves the repository.
pub(super) fn github_url(target: &str, base: &str, git_ref: &str) -> Option<String> {
    if !is_relative(target) {
        return None;
    }
    let (path, fragment) = target.split_once('#').unwrap_or((target, ""));
    let mut parts: Vec<&str> = base.split('/').filter(|part| !part.is_empty()).collect();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            name => parts.push(name),
        }
    }
    let mut url = format!("{REPOSITORY_URL}/blob/{git_ref}/{}", parts.join("/"));
    if !fragment.is_empty() {
        url.push('#');
        url.push_str(fragment);
    }
    Some(url)
}

/// Whether a link target points into the repository relative to the file.
pub(super) fn is_relative(target: &str) -> bool {
    !(target.is_empty()
        || target.starts_with('#')
        || target.starts_with('/')
        || target.starts_with('<')
        || target.contains("://")
        || target.starts_with("mailto:"))
}

/// Topics prepared for the index, in the order of `sources`.
pub(super) fn prepared(sources: &[DocSource], texts: &'static [String]) -> Vec<DocTopic> {
    sources
        .iter()
        .zip(texts)
        .map(|(source, text)| DocTopic {
            id: source.id,
            markdown: text.as_str(),
        })
        .collect()
}
