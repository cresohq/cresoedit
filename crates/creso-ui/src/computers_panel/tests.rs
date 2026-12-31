use std::path::PathBuf;

use creso_chats_client::protocol::AwayProject;

use super::{ComputerState, Section, matching, project_rows, show_empty};

#[test]
fn empty_hint_only_appears_in_an_open_connected_section() {
    assert_eq!(
        project_rows(None, "", true),
        Some((Section::Folded(None), vec![]))
    );
    assert_eq!(
        project_rows(Some(&[]), "", true),
        Some((Section::Folded(Some(0)), vec![]))
    );
    assert!(show_empty(Section::Open, &ComputerState::Connected, true));
    assert!(!show_empty(
        Section::Open,
        &ComputerState::NotReachable("offline".into()),
        true
    ));
    assert!(!show_empty(
        Section::Folded(Some(0)),
        &ComputerState::Connected,
        true
    ));
    assert!(!show_empty(Section::Open, &ComputerState::Connected, false));
}

#[test]
fn the_filter_finds_projects_by_their_name() {
    let project = |name: &str| AwayProject {
        path: PathBuf::from(format!("computer://a1/home/me/{name}")),
        name: name.to_owned(),
        pilot: None,
        routines: None,
    };
    let projects = [project("Shop"), project("website")];
    assert_eq!(
        project_rows(Some(&projects), " ", true),
        Some((Section::Folded(Some(2)), vec![]))
    );
    assert_eq!(
        project_rows(Some(&projects), "sho", true),
        Some((Section::Search, projects.iter().take(1).collect()))
    );
    assert_eq!(project_rows(Some(&projects), "missing", true), None);
    assert_eq!(
        project_rows(Some(&projects), "", false),
        Some((Section::Open, projects.iter().collect()))
    );
    let names = |query| {
        let found = matching(&projects, query);
        found.map(|found| found.name.as_str()).collect::<Vec<_>>()
    };
    assert_eq!(names(""), ["Shop", "website"]);
    assert_eq!(names(" sho "), ["Shop"]);
    assert_eq!(names("home"), [] as [&str; 0], "the folder does not count");
}
