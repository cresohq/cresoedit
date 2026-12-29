use std::path::PathBuf;

use creso_chats_client::protocol::AwayProject;

use super::matching;

#[test]
fn the_filter_finds_projects_by_their_name() {
    let project = |name: &str| AwayProject {
        path: PathBuf::from(format!("computer://a1/home/me/{name}")),
        name: name.to_owned(),
        pilot: None,
        routines: None,
    };
    let projects = [project("Shop"), project("website")];
    let names = |query| {
        let found = matching(&projects, query);
        found.map(|found| found.name.as_str()).collect::<Vec<_>>()
    };
    assert_eq!(names(""), ["Shop", "website"]);
    assert_eq!(names(" sho "), ["Shop"]);
    assert_eq!(names("home"), [] as [&str; 0], "the folder does not count");
}
