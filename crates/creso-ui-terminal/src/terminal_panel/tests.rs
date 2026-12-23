use super::{TabRemoval, remove_tab_from_list};

#[test]
fn restarting_the_only_tab_by_spawning_first_keeps_panel_open() {
    let mut tabs = vec![1_u64];

    // Restart spawns and activates the replacement tab before removing the exited tab.
    let replacement = 2_u64;
    tabs.push(replacement);
    let mut active = Some(replacement);

    let outcome = remove_tab_from_list(&mut tabs, &mut active, 1, |id| *id, |_| true);
    assert_eq!(outcome, TabRemoval::KeptActive);
    assert_eq!(tabs, vec![replacement]);
    assert_eq!(active, Some(replacement));
}

#[test]
fn restarting_one_of_several_tabs_keeps_other_tabs_and_activates_new_tab() {
    let mut tabs = vec![1_u64, 2, 3];

    let replacement = 4_u64;
    tabs.push(replacement);
    let mut active = Some(replacement);

    let outcome = remove_tab_from_list(&mut tabs, &mut active, 2, |id| *id, |_| true);
    assert_eq!(outcome, TabRemoval::KeptActive);
    assert_eq!(tabs, vec![1, 3, replacement]);
    assert_eq!(active, Some(replacement));
}

#[test]
fn closing_the_last_tab_directly_requests_hiding_the_panel() {
    let mut tabs = vec![1_u64];
    let mut active = Some(1_u64);

    let outcome = remove_tab_from_list(&mut tabs, &mut active, 1, |id| *id, |_| true);
    assert_eq!(outcome, TabRemoval::HidLastTab);
    assert_eq!(tabs, Vec::<u64>::new());
    assert_eq!(active, None);
}

#[test]
fn closing_active_tab_among_several_selects_neighbor() {
    let mut tabs = vec![1_u64, 2, 3];
    let mut active = Some(2_u64);

    let outcome = remove_tab_from_list(&mut tabs, &mut active, 2, |id| *id, |_| true);
    assert_eq!(outcome, TabRemoval::SelectedNext);
    assert_eq!(tabs, vec![1, 3]);
    assert_eq!(active, Some(3));
}

#[test]
fn closing_a_tab_never_selects_one_of_another_project() {
    // Odd ids belong to the active project, even ids to another one.
    let shown = |id: &u64| id % 2 == 1;
    let mut tabs = vec![1_u64, 2, 3, 4];
    let mut active = Some(3_u64);

    let outcome = remove_tab_from_list(&mut tabs, &mut active, 3, |id| *id, shown);
    assert_eq!(outcome, TabRemoval::SelectedNext);
    assert_eq!(active, Some(1));

    let outcome = remove_tab_from_list(&mut tabs, &mut active, 1, |id| *id, shown);
    assert_eq!(outcome, TabRemoval::HidLastTab);
    assert_eq!(active, None);
    assert_eq!(tabs, vec![2, 4], "the other project's tabs keep running");
}
