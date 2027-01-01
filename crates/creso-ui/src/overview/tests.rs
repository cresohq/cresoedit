use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use creso_agents::{AgentRunState, ProviderId};
use creso_chats_client::computers::{AddressError, ComputerState, PairingLink, Path as Taken};
use creso_ui_agents::away::Computer as Reached;
use creso_ui_chat::ChatStatus;

use super::rows::{
    Chat, Chats, Choices, Computer, Key, Known, Note, Project, Row, keep_order, rows, step,
};
use super::{trouble, way};

fn project(path: &str, chats: Option<&[&str]>) -> Project {
    Project {
        path: PathBuf::from(path),
        name: path.rsplit('/').next().unwrap_or_default().to_owned(),
        pinned: false,
        set_aside: false,
        is_missing: false,
        work: None,
        chats: chats.map_or(Chats::Unknown, |chats| {
            Chats::Known(chats.iter().map(|title| chat(title)).collect())
        }),
    }
}

fn chat(title: &str) -> Chat {
    Chat {
        id: format!("id-{title}"),
        title: title.to_owned(),
        provider: ProviderId::Codex,
        status: ChatStatus::Is(AgentRunState::Idle),
        marked: false,
    }
}

fn computer(name: &str, projects: Option<Vec<Project>>) -> Computer {
    Computer {
        id: format!("id-{name}"),
        name: name.to_owned(),
        folded: false,
        trouble: None,
        way: None,
        only_relay: None,
        is_connected: true,
        can_retry: false,
        projects,
    }
}

fn expanded(paths: &[&str]) -> Choices {
    Choices {
        expanded: paths.iter().map(PathBuf::from).collect(),
        ..Choices::default()
    }
}

fn search(query: &str) -> Choices {
    Choices {
        query: query.to_owned(),
        ..Choices::default()
    }
}

/// The list as a user reads it.
fn text(known: &Known, choices: &Choices) -> Vec<String> {
    let line = |row: Row| match row {
        Row::Here { folded } => format!("# here {folded:?}"),
        Row::Remote => String::from("== remote"),
        Row::Computer { name, count, .. } => format!("# {name} {count:?}"),
        Row::Project(project) => {
            let hint = project.hint.map(|hint| format!(" ({hint})"));
            let active = if project.is_active { "*" } else { "" };
            format!("{}{}{active}", project.name, hint.unwrap_or_default())
        }
        Row::Chat {
            chat,
            is_active,
            is_read_aloud,
            ..
        } => {
            let active = if is_active { "*" } else { "" };
            let speaker = if is_read_aloud { " (aloud)" } else { "" };
            format!("- {}{active}{speaker}", chat.title)
        }
        Row::Aside {
            is_open,
            count,
            work,
        } => format!("> {is_open} {count} {work:?}"),
        Row::Note { note, .. } => format!("{note:?}"),
        Row::Gap => String::new(),
        Row::Connect => String::from("+"),
    };
    let lines = rows(known, choices).into_iter().map(line);
    lines.filter(|line| !line.is_empty()).collect()
}

fn two_computers() -> Known {
    Known {
        here: vec![
            project("/work/shop", Some(&["new", "old"])),
            project("/work/site", None),
        ],
        computers: vec![computer(
            "Studio",
            Some(vec![project(
                "computer://a1/home/me/shop",
                Some(&["there"]),
            )]),
        )],
        here_has_heading: true,
        ..Known::default()
    }
}

/// One as the connections know it.
fn reached(state: ComputerState, path: Option<Taken>) -> Result<Reached, AddressError> {
    Ok(Reached {
        id: "desk".into(),
        name: "Desk".into(),
        address: PairingLink::read("10.1.2.3")?.address,
        state,
        about: None,
        path,
        only_relay: None,
    })
}

#[test]
fn the_way_to_a_computer_shows_only_what_is_known_and_never_next_to_trouble()
-> Result<(), AddressError> {
    let relay = || Some(Taken::Relay("relay.example.com".into()));
    let mut labels = BTreeSet::new();
    for path in [
        Some(Taken::Lan),
        Some(Taken::Tailscale),
        Some(Taken::Address),
        Some(Taken::Direct),
        Some(Taken::Internet),
        relay(),
    ] {
        let computer = reached(ComputerState::Connected, path)?;
        let way = way(&computer, false).map(|way| (way.label, way.explained));
        assert!(way.is_some(), "{:?}", computer.path);
        labels.extend(way);
    }
    assert_eq!(labels.len(), 6, "{labels:#?}");
    let of = |part: &str| labels.iter().any(|(_, explained)| explained.contains(part));
    assert!(of("relay.example.com") && of("10.1.2.3"), "{labels:#?}");

    assert_eq!(way(&reached(ComputerState::Connected, None)?, false), None);
    for state in [
        ComputerState::Connecting,
        ComputerState::NotReachable("no answer".into()),
        ComputerState::Revoked,
        ComputerState::SmartOff,
    ] {
        let computer = reached(state, relay())?;
        assert_eq!(way(&computer, false), None, "{:?}", computer.state);
        assert!(trouble(&computer).is_some(), "{:?}", computer.state);
    }
    Ok(())
}

#[test]
fn only_the_relay_on_a_mac_says_what_to_do_about_the_local_network() -> Result<(), AddressError> {
    let help = |path, on_a_mac| -> Result<bool, AddressError> {
        let way = way(&reached(ComputerState::Connected, Some(path))?, on_a_mac);
        Ok(way.is_some_and(|way| way.explained.contains("Local Network")))
    };
    let relay = || Taken::Relay("relay.example.com".into());
    assert!(help(relay(), true)?);
    assert!(!help(relay(), false)?);
    assert!(!help(Taken::Internet, true)?);
    Ok(())
}

#[test]
fn an_expanded_project_lists_its_chats_below_it() {
    let known = two_computers();
    let mut choices = expanded(&["/work/shop", "/work/site"]);
    choices.project = Some(PathBuf::from("/work/shop"));
    choices.chat = Some(String::from("id-old"));
    assert_eq!(
        text(&known, &choices),
        [
            "# here None",
            "shop*",
            "- new",
            "- old*",
            "site",
            "LoadingChats",
            "== remote",
            "# Studio None",
            "shop",
            "+"
        ]
    );
}

#[test]
fn a_chat_is_active_only_in_the_project_the_window_shows() {
    let mut known = two_computers();
    if let Some(here) = known.here.first_mut() {
        here.chats = Chats::Known(vec![chat("same")]);
    }
    if let Some(there) =
        (known.computers.first_mut()).and_then(|computer| computer.projects.as_mut()?.first_mut())
    {
        there.chats = Chats::Known(vec![chat("same")]);
    }
    let mut choices = expanded(&["/work/shop", "computer://a1/home/me/shop"]);
    choices.project = Some(PathBuf::from("computer://a1/home/me/shop"));
    choices.chat = Some(String::from("id-same"));
    assert_eq!(
        text(&known, &choices),
        [
            "# here None",
            "shop",
            "- same",
            "site",
            "== remote",
            "# Studio None",
            "shop*",
            "- same*",
            "+"
        ]
    );
}

#[test]
fn a_chat_that_is_read_aloud_says_so_in_whatever_project_the_window_is() {
    let mut choices = expanded(&["/work/shop"]);
    choices.project = Some(PathBuf::from("/work/site"));
    choices.read_aloud.insert(String::from("id-old"));
    let list = text(&two_computers(), &choices);
    assert_eq!(
        list.get(1..4),
        Some(&["shop", "- new", "- old (aloud)"].map(String::from)[..])
    );
}

#[test]
fn other_computers_have_one_title_above_all_of_them() {
    let mut known = two_computers();
    known.computers.push(computer("Laptop", None));
    let titles = |choices: &Choices| {
        let list = text(&known, choices);
        list.into_iter().filter(|line| line.contains('=')).count()
    };
    assert_eq!(titles(&Choices::default()), 1);
    assert_eq!(titles(&search("site")), 0, "nothing was found there");
}

#[test]
fn projects_of_one_computer_with_the_same_name_tell_where_they_are() {
    let known = Known {
        here: vec![
            project("/work/shop", None),
            project("/old/shop", None),
            project("/old/site", None),
        ],
        ..Known::default()
    };
    assert_eq!(
        text(&known, &Choices::default()),
        ["shop (work)", "shop (old)", "site", "+"]
    );
}

#[test]
fn a_search_finds_projects_everywhere_and_ignores_what_is_folded() {
    let mut known = two_computers();
    known.here_folded = true;
    for computer in &mut known.computers {
        computer.folded = true;
    }
    for (query, expected) in [
        (
            "",
            &["# here Some(2)", "== remote", "# Studio Some(1)", "+"][..],
        ),
        (
            "SHO",
            &["# here None", "shop", "== remote", "# Studio None", "shop"],
        ),
        ("site", &["# here None", "site"]),
        // The folder counts only here: nobody knows those of other computers by heart.
        ("work", &["# here None", "shop", "site"]),
        ("home", &["NoMatches"]),
    ] {
        assert_eq!(text(&known, &search(query)), expected, "{query}");
    }
}

#[test]
fn a_computer_without_projects_says_so_only_while_it_is_connected() {
    let mut known = Known {
        computers: vec![computer("Studio", Some(Vec::new()))],
        here: vec![project("/work/shop", None)],
        ..Known::default()
    };
    assert_eq!(
        text(&known, &Choices::default()),
        [
            "shop",
            "== remote",
            "# Studio None",
            "NoProjectsOn(\"Studio\")",
            "+"
        ]
    );
    for computer in &mut known.computers {
        computer.is_connected = false;
        computer.trouble = Some(String::from("Not reachable"));
    }
    assert_eq!(
        text(&known, &Choices::default()),
        ["shop", "== remote", "# Studio None", "+"]
    );
}

#[test]
fn nothing_to_list_is_explained() {
    let empty = Known::default();
    assert_eq!(text(&empty, &Choices::default()), ["NoProjects", "+"]);
    assert_eq!(text(&empty, &search("shop")), ["NoMatches"]);
    let broken = Known {
        broken: Some(String::from("damaged")),
        ..Known::default()
    };
    assert_eq!(
        text(&broken, &Choices::default()),
        ["NoProjects", "ComputersUnreadable(\"damaged\")", "+"]
    );

    let mut gone = project("/work/gone", None);
    gone.is_missing = true;
    let mut unreadable = project("/work/damaged", None);
    unreadable.chats = Chats::Unreadable;
    let known = Known {
        here: vec![gone, unreadable, project("/work/new", Some(&[]))],
        ..Known::default()
    };
    assert_eq!(
        text(
            &known,
            &expanded(&["/work/gone", "/work/damaged", "/work/new"])
        ),
        [
            "gone",
            "NoChats",
            "damaged",
            "ChatsUnreadable",
            "new",
            "NoChats",
            "+"
        ]
    );
}

#[test]
fn the_arrow_keys_skip_what_cannot_be_chosen() {
    let known = Known {
        here: vec![project("/work/shop", None)],
        ..Known::default()
    };
    let list = rows(&known, &expanded(&["/work/shop"]));
    assert!(matches!(
        list.get(1),
        Some(Row::Note {
            note: Note::LoadingChats,
            ..
        })
    ));
    let shop = Key::Project(PathBuf::from("/work/shop"));
    let gone = Key::Project(PathBuf::from("/work/gone"));
    for (name, from, by, expected) in [
        ("first", None, 1, (0, shop.clone())),
        ("last", None, -1, (3, Key::Connect)),
        ("over the note", Some(&shop), 1, (3, Key::Connect)),
        (
            "back over the note",
            Some(&Key::Connect),
            -1,
            (0, shop.clone()),
        ),
        ("not beyond the start", Some(&shop), -1, (0, shop.clone())),
        (
            "not beyond the end",
            Some(&Key::Connect),
            1,
            (3, Key::Connect),
        ),
        ("the row is gone", Some(&gone), 1, (0, shop.clone())),
    ] {
        assert_eq!(step(&list, from, by), Some(expected), "{name}");
    }
    assert_eq!(step(&[], None, 1), None);
}

#[test]
fn projects_stay_where_they_are_while_the_list_is_open() {
    let mut order = Vec::new();
    for (name, now, pinned, expected) in [
        ("opened", "/a /b /c", "", "/a /b /c"),
        (
            "another project is the most recent",
            "/c /a /b",
            "",
            "/a /b /c",
        ),
        (
            "a new project comes first",
            "/d /c /a /b",
            "",
            "/d /a /b /c",
        ),
        ("a pinned one goes up", "/c /d /a /b", "/c", "/c /d /a /b"),
        ("one is gone", "/c /a /b", "/c", "/c /a /b"),
    ] {
        let mut projects: Vec<Project> = now.split(' ').map(|path| project(path, None)).collect();
        for project in &mut projects {
            project.pinned = project.path.as_path() == Path::new(pinned);
        }
        keep_order(&mut projects, &mut order);
        let shown: Vec<_> = projects.iter().map(|p| p.path.to_string_lossy()).collect();
        assert_eq!(shown.join(" "), expected, "{name}");
    }
}

#[test]
fn projects_that_are_set_aside_wait_in_a_folder_below_the_others() {
    let mut known = two_computers();
    for (path, run_state) in [
        ("/old/shop", AgentRunState::Working),
        ("/old/blog", AgentRunState::WaitingForApproval),
    ] {
        let mut aside = project(path, None);
        aside.set_aside = true;
        aside.work = Some(ChatStatus::Is(run_state));
        known.here.insert(0, aside);
    }
    known.computers.clear();
    known.here_has_heading = false;
    let waits = "> false 2 Some(Is(WaitingForApproval))";
    let list = |choices: &Choices| text(&known, choices);
    let mut choices = Choices::default();
    assert_eq!(list(&choices), ["shop (work)", "site", waits, "+"]);
    // The project of the window stays in sight, and its own row says what happens there.
    choices.project = Some(PathBuf::from("/old/blog"));
    let works = "> false 2 Some(Is(Working))";
    assert_eq!(list(&choices), ["shop (work)", "site", works, "blog*", "+"]);
    choices.aside_open = true;
    let open = [
        "shop (work)",
        "site",
        "> true 2 None",
        "blog*",
        "shop (old)",
        "+",
    ];
    assert_eq!(list(&choices), open);
    assert_eq!(list(&search("blo")), ["blog"], "a search needs no folder");
}
