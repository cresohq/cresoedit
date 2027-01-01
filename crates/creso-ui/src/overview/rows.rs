//! The rows of the overview, made from what is known about computers, projects, and chats.
//!
//! Everything here is plain data, so a changed chat costs one comparison of the lists.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use creso_agents::{AgentRunState, ProviderId};
use creso_ui_chat::ChatStatus;

/// What the overview knows at one moment.
#[derive(Debug, Default)]
pub(super) struct Known {
    pub(super) here: Vec<Project>,
    pub(super) computers: Vec<Computer>,
    /// The projects of this computer get a heading. Without a connection the list needs none.
    pub(super) here_has_heading: bool,
    pub(super) here_folded: bool,
    /// Why the list of computers cannot be read.
    pub(super) broken: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Computer {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) folded: bool,
    /// What is wrong with the connection.
    pub(super) trouble: Option<String>,
    pub(super) way: Option<Way>,
    /// For a computer of Smart Connect.
    pub(super) only_relay: Option<bool>,
    pub(super) is_connected: bool,
    pub(super) can_retry: bool,
    /// `None` before it told which projects it has.
    pub(super) projects: Option<Vec<Project>>,
}

/// The way the data to a computer takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Way {
    pub(super) label: String,
    pub(super) explained: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Project {
    pub(super) path: PathBuf,
    pub(super) name: String,
    pub(super) pinned: bool,
    /// It is rarely needed and has its place in the folder below the others.
    pub(super) set_aside: bool,
    pub(super) is_missing: bool,
    pub(super) work: Option<ChatStatus>,
    pub(super) chats: Chats,
}

/// The open chats of a project, newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Chats {
    /// They are not read before the project is expanded.
    Unknown,
    Unreadable,
    Known(Vec<Chat>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Chat {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) provider: ProviderId,
    pub(super) status: ChatStatus,
    /// The user marked it to come back to it.
    pub(super) marked: bool,
}

/// What the user did with the list.
#[derive(Debug, Default)]
pub(super) struct Choices {
    pub(super) query: String,
    pub(super) expanded: BTreeSet<PathBuf>,
    /// The folder of the projects that are set aside is open.
    pub(super) aside_open: bool,
    /// The project and the chat the window shows.
    pub(super) project: Option<PathBuf>,
    pub(super) chat: Option<String>,
    /// The chats the window reads a reply of aloud.
    pub(super) read_aloud: BTreeSet<String>,
}

/// Names a row while the list around it changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Key {
    /// `None` is this computer.
    Computer(Option<String>),
    /// The folder of the projects that are set aside.
    Aside,
    Project(PathBuf),
    Chat(PathBuf, String),
    Connect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Row {
    Here {
        /// The number of projects while they are folded away. A search unfolds them.
        folded: Option<usize>,
    },
    /// The title above the other computers.
    Remote,
    Computer {
        id: String,
        name: String,
        is_folded: bool,
        count: Option<usize>,
        trouble: Option<String>,
        way: Option<Way>,
        only_relay: Option<bool>,
        can_retry: bool,
    },
    /// The folder of the projects that are set aside.
    Aside {
        is_open: bool,
        count: usize,
        /// What the agents do in the projects it hides.
        work: Option<ChatStatus>,
    },
    Project(ProjectRow),
    Chat {
        project: PathBuf,
        chat: Chat,
        is_active: bool,
        is_read_aloud: bool,
    },
    Note {
        note: Note,
        indented: bool,
    },
    /// Room between two parts of the list.
    Gap,
    Connect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent marks of a row, not one state"
)]
pub(super) struct ProjectRow {
    pub(super) path: PathBuf,
    pub(super) name: String,
    /// Where it is, when another project of its computer has the same name.
    pub(super) hint: Option<String>,
    pub(super) pinned: bool,
    pub(super) set_aside: bool,
    pub(super) is_missing: bool,
    pub(super) is_active: bool,
    pub(super) is_expanded: bool,
    pub(super) work: Option<ChatStatus>,
}

/// A line that explains why something is not listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Note {
    NoProjects,
    NoMatches,
    NoProjectsOn(String),
    NoChats,
    LoadingChats,
    ChatsUnreadable,
    ComputersUnreadable(String),
}

impl Row {
    /// `None` for a row nobody can choose.
    pub(super) fn key(&self) -> Option<Key> {
        Some(match self {
            Self::Here { .. } => Key::Computer(None),
            Self::Computer { id, .. } => Key::Computer(Some(id.clone())),
            Self::Project(project) => Key::Project(project.path.clone()),
            Self::Chat { project, chat, .. } => Key::Chat(project.clone(), chat.id.clone()),
            Self::Aside { .. } => Key::Aside,
            Self::Remote | Self::Note { .. } | Self::Gap => return None,
            Self::Connect => Key::Connect,
        })
    }
}

/// Keeps the projects where the user sees them: opening one makes it the most recent, and the rows
/// must not move under the mouse. `order` is what the list showed; a project it does not have comes
/// first. Pinned projects stay above the others.
pub(super) fn keep_order(projects: &mut [Project], order: &mut Vec<PathBuf>) {
    let places: HashMap<&Path, usize> = (order.iter().enumerate())
        .map(|(place, path)| (path.as_path(), place))
        .collect();
    projects.sort_by_key(|project| (!project.pinned, places.get(&*project.path).copied()));
    *order = projects
        .iter()
        .map(|project| project.path.clone())
        .collect();
}

/// The list as it is drawn, top to bottom.
pub(super) fn rows(known: &Known, choices: &Choices) -> Vec<Row> {
    let query = choices.query.trim().to_lowercase();
    let searches = !query.is_empty();
    let mut rows = Vec::new();
    let mut found = false;

    let here: Vec<&Project> = (known.here.iter())
        .filter(|project| is_match(project, &query, true))
        .collect();
    let is_folded = known.here_has_heading && known.here_folded && !searches;
    if known.here_has_heading && (!searches || !here.is_empty()) {
        rows.push(Row::Here {
            folded: is_folded.then_some(here.len()),
        });
    }
    if !is_folded {
        found |= !here.is_empty();
        add_projects_here(&here, choices, searches, &mut rows);
        if known.here.is_empty() && !searches {
            rows.push(note(Note::NoProjects, false));
        }
    }

    let mut has_title = false;
    for computer in &known.computers {
        let projects = computer.projects.as_deref();
        let matching: Vec<&Project> = (projects.unwrap_or_default().iter())
            .filter(|project| is_match(project, &query, false))
            .collect();
        if searches && matching.is_empty() {
            continue;
        }
        found = true;
        if !searches {
            rows.push(Row::Gap);
        }
        if !has_title {
            has_title = true;
            rows.push(Row::Remote);
        }
        let is_folded = computer.folded && !searches;
        rows.push(Row::Computer {
            id: computer.id.clone(),
            name: computer.name.clone(),
            is_folded,
            count: projects.map(<[_]>::len).filter(|_| is_folded),
            trouble: computer.trouble.clone(),
            way: computer.way.clone(),
            only_relay: computer.only_relay,
            can_retry: computer.can_retry,
        });
        if is_folded {
            continue;
        }
        if matching.is_empty() && computer.is_connected {
            rows.push(note(Note::NoProjectsOn(computer.name.clone()), false));
        }
        let twice = names_twice(&matching);
        add_projects(&matching, &twice, choices, &mut rows);
    }

    if let Some(error) = &known.broken {
        rows.push(note(Note::ComputersUnreadable(error.clone()), false));
    }
    if searches && !found {
        rows.push(note(Note::NoMatches, false));
    }
    if !searches {
        rows.push(Row::Gap);
        rows.push(Row::Connect);
    }
    rows
}

const fn note(note: Note, indented: bool) -> Row {
    Row::Note { note, indented }
}

/// Whether `project` has the lowercase `query` in its name, or here also in its path.
fn is_match(project: &Project, query: &str, with_path: bool) -> bool {
    let path = || project.path.to_string_lossy().to_lowercase();
    project.name.to_lowercase().contains(query) || (with_path && path().contains(query))
}

/// Lists the projects of this computer, and those that are set aside in a folder below the others. A
/// search finds both alike.
fn add_projects_here(here: &[&Project], choices: &Choices, searches: bool, rows: &mut Vec<Row>) {
    let twice = names_twice(here);
    let (aside, others): (Vec<&Project>, Vec<&Project>) = here
        .iter()
        .partition(|project| project.set_aside && !searches);
    add_projects(&others, &twice, choices, rows);
    if aside.is_empty() {
        return;
    }
    let (shown, hidden): (Vec<&Project>, Vec<&Project>) =
        (aside.iter()).partition(|project| !is_hidden(project, choices));
    rows.push(Row::Aside {
        is_open: choices.aside_open,
        count: aside.len(),
        work: hidden
            .iter()
            .filter_map(|project| project.work)
            .min_by_key(|work| urgency(*work)),
    });
    add_projects(&shown, &twice, choices, rows);
}

/// Whether the closed folder hides `project`. The one the window shows stays in sight.
pub(super) fn is_hidden(project: &Project, choices: &Choices) -> bool {
    project.set_aside
        && !choices.aside_open
        && choices.query.trim().is_empty()
        && choices.project.as_deref() != Some(&*project.path)
}

/// Sorts what agents do by how much it is the user's turn.
const fn urgency(work: ChatStatus) -> u8 {
    match work {
        ChatStatus::Is(AgentRunState::WaitingForApproval) => 0,
        ChatStatus::Is(_) => 1,
        ChatStatus::Background | ChatStatus::WaitsForLimit => 2,
    }
}

/// The names that more than one of `projects` has.
fn names_twice<'a>(projects: &[&'a Project]) -> HashSet<&'a str> {
    let mut seen = HashSet::new();
    let names = projects.iter().map(|project| project.name.as_str());
    names.filter(|name| !seen.insert(*name)).collect()
}

fn add_projects(
    projects: &[&Project],
    twice: &HashSet<&str>,
    choices: &Choices,
    rows: &mut Vec<Row>,
) {
    for project in projects {
        let is_expanded = choices.expanded.contains(&project.path);
        let is_active = choices.project.as_deref() == Some(&*project.path);
        let is_twice = twice.contains(&*project.name);
        rows.push(Row::Project(ProjectRow {
            path: project.path.clone(),
            name: project.name.clone(),
            hint: is_twice.then(|| parent_folder(&project.path)).flatten(),
            pinned: project.pinned,
            set_aside: project.set_aside,
            is_missing: project.is_missing,
            is_active,
            is_expanded,
            work: project.work,
        }));
        if !is_expanded {
            continue;
        }
        match &project.chats {
            // A folder that is gone has no chats to wait for.
            Chats::Unknown if project.is_missing => rows.push(note(Note::NoChats, true)),
            Chats::Unknown => rows.push(note(Note::LoadingChats, true)),
            Chats::Unreadable => rows.push(note(Note::ChatsUnreadable, true)),
            Chats::Known(chats) if chats.is_empty() => rows.push(note(Note::NoChats, true)),
            Chats::Known(chats) => rows.extend(chats.iter().map(|chat| Row::Chat {
                project: project.path.clone(),
                chat: chat.clone(),
                is_active: is_active && choices.chat.as_deref() == Some(&*chat.id),
                is_read_aloud: choices.read_aloud.contains(&chat.id),
            })),
        }
    }
}

/// The name of the folder the project is in. The path may be one of another system.
fn parent_folder(path: &Path) -> Option<String> {
    let path = path.to_string_lossy();
    let mut folders = path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']);
    folders.nth(1).map(str::to_owned)
}

/// The row that is `by` rows after the one with `key` among those that can be chosen, and its
/// place. Without a chosen row, it starts at the end the move comes from.
pub(super) fn step(rows: &[Row], key: Option<&Key>, by: isize) -> Option<(usize, Key)> {
    let keys: Vec<(usize, Key)> = (rows.iter().enumerate())
        .filter_map(|(index, row)| Some((index, row.key()?)))
        .collect();
    let at = key.and_then(|key| keys.iter().position(|(_, known)| known == key));
    let last = keys.len().checked_sub(1)?;
    let next = match at {
        Some(at) => at.saturating_add_signed(by).min(last),
        None if by < 0 => last,
        None => 0,
    };
    keys.into_iter().nth(next)
}
