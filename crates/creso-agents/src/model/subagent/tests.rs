use super::*;

fn call(id: &str, status: ToolCallStatus) -> ToolCallInfo {
    ToolCallInfo {
        call_id: id.to_owned(),
        name: String::from("execute"),
        summary: id.to_owned(),
        output: None,
        status,
        touched_files: Vec::new(),
        subagent: None,
        parent_call_id: None,
    }
}

fn launch(id: &str, status: ToolCallStatus) -> ToolCallInfo {
    ToolCallInfo {
        subagent: Some(SubagentInfo {
            label: String::from("Explore"),
            ..SubagentInfo::default()
        }),
        ..call(id, status)
    }
}

fn child(id: &str, parent: &str, status: ToolCallStatus) -> ToolCallInfo {
    ToolCallInfo {
        parent_call_id: Some(parent.to_owned()),
        ..call(id, status)
    }
}

fn ids(entries: &[ToolCallEntry<'_>]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| match entry {
            ToolCallEntry::Call { call, .. } => call.call_id.clone(),
            ToolCallEntry::Subagent {
                launch, children, ..
            } => {
                let kids: Vec<&str> = children.iter().map(|(_, c)| c.call_id.as_str()).collect();
                format!("{}[{}]", launch.call_id, kids.join(","))
            }
        })
        .collect()
}

#[test]
fn nests_children_under_their_launch_in_order() {
    let calls = vec![
        call("a", ToolCallStatus::Completed),
        launch("s1", ToolCallStatus::Running),
        launch("s2", ToolCallStatus::Running),
        child("c1", "s1", ToolCallStatus::Completed),
        child("c2", "s2", ToolCallStatus::Running),
        call("b", ToolCallStatus::Completed),
        child("c3", "s1", ToolCallStatus::Running),
    ];
    let entries = group_tool_calls(&calls);
    assert_eq!(ids(&entries), ["a", "s1[c1,c3]", "s2[c2]", "b"]);
}

#[test]
fn keeps_children_without_a_known_launch_top_level() {
    let calls = vec![
        child("c1", "elsewhere", ToolCallStatus::Completed),
        call("a", ToolCallStatus::Completed),
        child("self", "self", ToolCallStatus::Completed),
    ];
    assert_eq!(ids(&group_tool_calls(&calls)), ["c1", "a", "self"]);
}

#[test]
fn child_before_its_launch_stays_top_level() {
    let calls = vec![
        child("c1", "s1", ToolCallStatus::Completed),
        launch("s1", ToolCallStatus::Running),
    ];
    assert_eq!(ids(&group_tool_calls(&calls)), ["c1", "s1[]"]);
}

#[test]
fn nested_subagents_group_under_the_inner_launch() {
    let mut inner = launch("s2", ToolCallStatus::Running);
    inner.parent_call_id = Some(String::from("s1"));
    let calls = vec![
        launch("s1", ToolCallStatus::Running),
        inner,
        child("c", "s2", ToolCallStatus::Running),
    ];
    // The inner launch is a child of the outer one; its own calls stay with it only when it is
    // top-level, so they fall back to top-level here rather than vanish.
    assert_eq!(ids(&group_tool_calls(&calls)), ["s1[s2]", "c"]);
}

#[test]
fn status_prefers_the_reported_state() {
    let mut done = launch("s", ToolCallStatus::Running);
    if let Some(info) = done.subagent.as_mut() {
        info.state = Some(SubagentState::Completed);
    }
    assert_eq!(subagent_status(&done, &[]), ToolCallStatus::Completed);
    if let Some(info) = done.subagent.as_mut() {
        info.state = Some(SubagentState::Stopped);
    }
    assert_eq!(subagent_status(&done, &[]), ToolCallStatus::Failed);
}

#[test]
fn completed_launch_with_running_children_shows_running() {
    let launched = launch("s", ToolCallStatus::Completed);
    let running = child("c", "s", ToolCallStatus::Running);
    let done = child("d", "s", ToolCallStatus::Completed);
    assert_eq!(
        subagent_status(&launched, &[(1, &running)]),
        ToolCallStatus::Running
    );
    assert_eq!(
        subagent_status(&launched, &[(1, &done)]),
        ToolCallStatus::Completed
    );
}

#[test]
fn merge_keeps_known_fields_and_takes_new_ones() {
    let mut known = launch("s", ToolCallStatus::Running);
    let mut update = call("s", ToolCallStatus::Completed);
    update.summary = String::new();
    update.subagent = Some(SubagentInfo {
        answer: Some(String::from("3")),
        ..SubagentInfo::default()
    });
    known.merge_update(update);
    let info = known.subagent.clone().unwrap_or_default();
    assert_eq!(info.label, "Explore");
    assert_eq!(info.answer.as_deref(), Some("3"));
    assert_eq!(known.status, ToolCallStatus::Completed);
    assert_eq!(known.summary, "s");

    let mut plain = call("x", ToolCallStatus::Running);
    plain.merge_update(child("x", "s", ToolCallStatus::Completed));
    assert_eq!(plain.parent_call_id.as_deref(), Some("s"));
    plain.merge_update(call("x", ToolCallStatus::Completed));
    assert_eq!(plain.parent_call_id.as_deref(), Some("s"));
}

#[test]
fn old_tool_calls_deserialize_without_subagent_fields() -> Result<(), serde_json::Error> {
    let json = r#"{"call_id":"1","name":"read","summary":"Read a","output":null,
        "status":"Completed","touched_files":[]}"#;
    let parsed: ToolCallInfo = serde_json::from_str(json)?;
    assert!(parsed.subagent.is_none() && parsed.parent_call_id.is_none());
    let written = serde_json::to_string(&parsed)?;
    assert!(!written.contains("subagent") && !written.contains("parent_call_id"));
    Ok(())
}

#[test]
fn title_names_the_agent() {
    assert_eq!(SubagentInfo::default().title(), "Subagent");
    let info = SubagentInfo {
        label: String::from(" Explore "),
        ..SubagentInfo::default()
    };
    assert_eq!(info.title(), "Subagent · Explore");
}
