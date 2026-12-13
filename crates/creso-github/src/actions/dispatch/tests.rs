use super::{DispatchRequest, InputKind, WorkflowInput, parse_dispatch_inputs};

const FULL: &str = r#"
name: Release   # comment
on:
  push:
    branches: [main]
  workflow_dispatch:
    inputs:
      channel:
        description: "Release channel"
        required: true
        default: 'beta'
        type: choice
        options:
        - beta
        - "stable"
      dry-run:
        description: |
          Only build,
          do not publish
        type: boolean
        default: true
      count:
        type: number
      target:
        type: environment
      note: # free text
        description: "Note with a # hash"
jobs:
  build:
    runs-on: ubuntu-latest
"#;

#[test]
fn reads_inputs_of_every_type() -> Result<(), String> {
    let inputs = parse_dispatch_inputs(FULL).ok_or("no workflow_dispatch")?;
    let names: Vec<&str> = inputs.iter().map(|input| input.name.as_str()).collect();
    assert_eq!(names, ["channel", "dry-run", "count", "target", "note"]);
    let channel = inputs.first().ok_or("missing channel")?;
    assert!(channel.required);
    assert_eq!(channel.default, "beta");
    assert_eq!(channel.description, "Release channel");
    assert_eq!(
        channel.kind,
        InputKind::Choice(vec![String::from("beta"), String::from("stable")])
    );
    let dry_run = inputs.get(1).ok_or("missing dry-run")?;
    assert_eq!(dry_run.kind, InputKind::Boolean);
    assert_eq!(dry_run.default, "true");
    assert_eq!(dry_run.description, "Only build, do not publish");
    assert_eq!(inputs.get(2).map(|i| &i.kind), Some(&InputKind::Number));
    assert_eq!(
        inputs.get(3).map(|i| &i.kind),
        Some(&InputKind::Environment)
    );
    let note = inputs.get(4).ok_or("missing note")?;
    assert_eq!(note.kind, InputKind::String);
    assert_eq!(note.description, "Note with a # hash");
    Ok(())
}

#[test]
fn detects_dispatch_without_inputs_in_every_trigger_form() {
    for yaml in [
        "on: workflow_dispatch\njobs: {}\n",
        "on: [push, workflow_dispatch]\n",
        "'on':\n  workflow_dispatch:\n  push:\n",
        "on:\n  - push\n  - workflow_dispatch\n",
        "on:\n- workflow_dispatch\n",
        "true:\n  workflow_dispatch: {}\n",
        "on:\n  workflow_dispatch:\n    inputs: {}\n",
    ] {
        assert_eq!(parse_dispatch_inputs(yaml), Some(Vec::new()), "{yaml}");
    }
}

#[test]
fn rejects_workflows_without_dispatch() {
    for yaml in [
        "on: push\n",
        "on: [push, pull_request]\n",
        "on:\n  push:\n    branches: [main]\n  # workflow_dispatch:\n",
        "name: x\njobs:\n  workflow_dispatch:\n    runs-on: x\n",
        "",
    ] {
        assert_eq!(parse_dispatch_inputs(yaml), None, "{yaml}");
    }
}

#[test]
fn apostrophes_in_plain_values_and_escaped_quotes() -> Result<(), String> {
    let yaml = "on:\n  workflow_dispatch:\n    inputs:\n      mode:\n        default: don't-care  # fallback\n        description: 'it''s # here' # note\n      other:\n        description: \"say \\\"hi\\\" # x\"\n";
    let inputs = parse_dispatch_inputs(yaml).ok_or("no dispatch")?;
    let mode = inputs.first().ok_or("missing mode")?;
    assert_eq!(mode.default, "don't-care");
    assert_eq!(mode.description, "it's # here");
    let other = inputs.get(1).ok_or("missing other")?;
    assert_eq!(other.description, "say \"hi\" # x");
    Ok(())
}

#[test]
fn reads_flow_options() -> Result<(), String> {
    let yaml = "on:\n  workflow_dispatch:\n    inputs:\n      level:\n        type: choice\n        options: [low, 'high']\n";
    let inputs = parse_dispatch_inputs(yaml).ok_or("no dispatch")?;
    assert_eq!(
        inputs.first().map(|input| &input.kind),
        Some(&InputKind::Choice(vec![
            String::from("low"),
            String::from("high")
        ]))
    );
    Ok(())
}

fn input(name: &str, required: bool, kind: InputKind) -> WorkflowInput {
    WorkflowInput {
        name: name.to_owned(),
        description: String::new(),
        required,
        default: String::new(),
        kind,
    }
}

#[test]
fn builds_requests_and_skips_empty_optional_inputs() -> Result<(), String> {
    let inputs = [
        input(
            "channel",
            true,
            InputKind::Choice(vec![String::from("beta")]),
        ),
        input("dry-run", false, InputKind::Boolean),
        input("note", false, InputKind::String),
        input("count", false, InputKind::Number),
    ];
    let values = [
        String::from("beta"),
        String::from("false"),
        String::new(),
        String::from(" 3.5 "),
    ];
    let request = DispatchRequest::build(7, " main ", &inputs, &values)?;
    assert_eq!(request.workflow_id, 7);
    assert_eq!(request.git_ref, "main");
    assert_eq!(
        request.inputs,
        [
            (String::from("channel"), String::from("beta")),
            (String::from("dry-run"), String::from("false")),
            (String::from("count"), String::from("3.5")),
        ]
    );
    Ok(())
}

#[test]
fn rejects_invalid_refs_and_values() {
    let required = [input("channel", true, InputKind::String)];
    assert!(DispatchRequest::build(1, "", &[], &[]).is_err());
    assert!(DispatchRequest::build(1, "my branch", &[], &[]).is_err());
    assert!(DispatchRequest::build(1, "--help", &[], &[]).is_err());
    assert!(DispatchRequest::build(1, "main", &required, &[String::new()]).is_err());
    assert!(DispatchRequest::build(1, "main", &required, &[]).is_err());
    let typed = [
        input("flag", false, InputKind::Boolean),
        input("n", false, InputKind::Number),
        input("pick", false, InputKind::Choice(vec![String::from("a")])),
    ];
    let bad_values = [
        [String::from("yes"), String::new(), String::new()],
        [String::new(), String::from("ten"), String::new()],
        [String::new(), String::new(), String::from("b")],
    ];
    for values in bad_values {
        assert!(DispatchRequest::build(1, "main", &typed, &values).is_err());
    }
    let odd_name = [input("a=b", false, InputKind::String)];
    assert!(DispatchRequest::build(1, "main", &odd_name, &[String::from("x")]).is_err());
}

#[test]
fn reads_real_workflow_files() -> Result<(), String> {
    let packages = "\nname: Linux Packages\nrun-name: Linux Packages ${{ inputs.release_tag || github.ref_name }}\n\n# Builds the AppImage: it publishes nothing.\non:\n  workflow_dispatch:\n    inputs:\n      release_tag:\n        description: Release tag to build (for example v2.2.0). Empty builds the selected ref.\n        required: false\n        default: ''\n\npermissions:\n  contents: read\n";
    let inputs = parse_dispatch_inputs(packages).ok_or("no dispatch")?;
    let tag = inputs.first().ok_or("missing input")?;
    assert_eq!(tag.name, "release_tag");
    assert!(!tag.required);
    assert_eq!(tag.default, "");
    assert_eq!(
        tag.description,
        "Release tag to build (for example v2.2.0). Empty builds the selected ref."
    );
    let ci = "\nname: CI\n\non:\n  push:\n    branches: [main]\n  pull_request:\n\npermissions:\n  contents: read\n";
    assert_eq!(parse_dispatch_inputs(ci), None);
    Ok(())
}
