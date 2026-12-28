//! Commands of packages that run a session, with a shell script as the extension.

use std::error::Error;
use std::sync::Arc;

use creso_extension_api::dialog::{Answer, Response as Reply};

use super::super::super::package::Package;
use super::super::super::tests::archive;
use super::super::super::{AddonRuntime, CommandOutcome, NativeExtension, host_platform};
use crate::ExtensionError;
use crate::editor_api::{CommandEffect, CommandRequest, Document};
use crate::session::SessionRegistry;

type TestResult = Result<(), Box<dyn Error>>;

/// Answers every request with `$value`; `$count` counts them and `$line` is the request.
const SESSION: &str = r#"#!/bin/sh
read -r line
echo '{"type":"ready","api_version":1,"capabilities":["ui.views","extension.event"]}'
count=0
while read -r line; do
    case "$line" in
        *'"type":"request"'*) ;;
        *'"type":"shutdown"'*) exit 0 ;;
        *) continue ;;
    esac
    count=$((count + 1))
    id=$(printf '%s' "$line" | sed 's/.*"type":"request","id":\([0-9]*\).*/\1/')
    value='{"type":"none"}'
    ANSWER
    printf '{"type":"result","id":%s,"value":%s}\n' "$id" "$value"
done
"#;

fn extension(answer: &str) -> Result<Arc<NativeExtension>, Box<dyn Error>> {
    package(&SESSION.replace("ANSWER", answer))
}

/// The test package with `script` as its executable.
fn package(script: &str) -> Result<Arc<NativeExtension>, Box<dyn Error>> {
    let manifest = format!(
        r#"
id = "third-party.session"
name = "Session"
description = "Commands in a session."
version = "1.0.0"
api_version = 1
kind = "extension"
platform = "{}"

[[views]]
id = "status"
kind = "status"
title = "Status"

[[commands]]
id = "plain"
label = "Plain"

[[commands]]
id = "read"
label = "Read"
access = "read-document"
project = true

[[commands]]
id = "edit"
label = "Edit"
access = "edit-document"
"#,
        host_platform()
    );
    let package = Package::read(&archive(&manifest, Some(("plugin", script.as_bytes())))?)?;
    let AddonRuntime::Extension(extension) = package.activate(None)? else {
        return Err("missing runtime".into());
    };
    Ok(extension)
}

fn request(command: &str) -> CommandRequest<'_> {
    CommandRequest {
        command,
        project: Some("/project".into()),
        document: Some(Document::new("plain", "one two", 4..7).with_path("/project/a.txt")),
        ..CommandRequest::default()
    }
}

fn message(outcome: CommandOutcome) -> Result<String, Box<dyn Error>> {
    match outcome {
        CommandOutcome::Editor(CommandEffect::Message { text }) => Ok(text),
        other => Err(format!("unexpected outcome {other:?}").into()),
    }
}

#[test]
fn commands_and_answers_share_one_running_session() -> TestResult {
    let extension = extension(r#"value="{\"type\":\"message\",\"text\":\"$count\"}""#)?;
    let registry = Arc::new(SessionRegistry::default());
    extension.attach(3, Arc::clone(&registry));
    assert_eq!(registry.running(), 0);
    assert_eq!(message(extension.run(&request("plain"))?)?, "1");
    // The session stays for the next command.
    assert!(registry.has_session(3, "third-party.session"));
    assert_eq!(message(extension.run(&request("read"))?)?, "2");
    let answer = Answer::new("t", Reply::Cancelled);
    assert_eq!(message(extension.answer(&request("plain"), answer)?)?, "3");
    // It also survives a reload of the extension list, which replaces the runtime.
    drop(extension);
    assert!(registry.has_session(3, "third-party.session"));
    let reloaded = self::extension("")?;
    reloaded.attach(3, Arc::clone(&registry));
    assert_eq!(message(reloaded.run(&request("plain"))?)?, "4");
    registry.stop_extension("third-party.session");
    assert_eq!(registry.running(), 0);
    Ok(())
}

#[test]
fn unreadable_messages_end_the_session_and_reach_the_log() -> TestResult {
    let extension = extension("echo 'not json'")?;
    let registry = Arc::new(SessionRegistry::default());
    extension.attach(4, Arc::clone(&registry));
    assert!(extension.run(&request("plain")).is_err());
    assert_eq!(registry.running(), 0);
    // The author needs to know which rule the message broke.
    let log = crate::logs::entries("third-party.session");
    assert!(
        log.iter().any(|entry| {
            entry.kind == crate::logs::LogKind::Error
                && entry.text.starts_with("Unreadable message: ")
        }),
        "{log:?}"
    );
    Ok(())
}

#[test]
fn a_session_without_events_gets_its_commands_in_an_own_run() -> TestResult {
    let extension = package(
        r#"#!/bin/sh
read -r line
case "$line" in
    *'"type":"hello"'*) echo '{"type":"ready","api_version":1,"capabilities":["ui.views"]}' ;;
    *) echo '{"api_version":1,"payload":{"type":"message","text":"own run"}}'; exit 0 ;;
esac
while read -r line; do :; done
"#,
    )?;
    assert_eq!(message(extension.run(&request("plain"))?)?, "own run");
    Ok(())
}

#[test]
fn an_answer_arrives_without_the_document_it_was_asked_for() -> TestResult {
    let extension = extension(
        r#"case "$line" in *'"document"'*) ;; *) value='{"type":"message","text":"no document"}' ;; esac"#,
    )?;
    let without = CommandRequest {
        command: "edit",
        ..CommandRequest::default()
    };
    let answer = Answer::new("t", Reply::Cancelled);
    assert_eq!(message(extension.answer(&without, answer)?)?, "no document");
    Ok(())
}

#[test]
fn a_command_may_return_more_than_other_requests() -> TestResult {
    // 3 MiB of new text: more than a view or tool may answer with, but one line.
    let extension = extension(
        r#"text=$(head -c 3145728 /dev/zero | tr '\0' x)
    value="{\"type\":\"edit_document\",\"edits\":[{\"range\":{\"start\":0,\"end\":3},\"text\":\"$text\"}]}""#,
    )?;
    assert!(matches!(
        extension.run(&request("edit"))?,
        CommandOutcome::EditDocument { edits, .. }
            if edits.iter().map(|edit| edit.text.len()).sum::<usize>() == 3 * 1024 * 1024
    ));
    Ok(())
}

#[test]
fn a_crashed_session_starts_again_for_the_next_command() -> TestResult {
    let extension = extension(r#"case "$line" in *'"id":"plain"'*) exit 3 ;; esac"#)?;
    assert!(extension.run(&request("plain")).is_err());
    assert!(matches!(
        extension.run(&request("read"))?,
        CommandOutcome::Editor(CommandEffect::None)
    ));
    Ok(())
}

#[test]
fn commands_receive_the_context_their_manifest_asks_for() -> TestResult {
    // Fails unless exactly the declared context arrived.
    let extension = extension(
        r#"document=no; case "$line" in *'"text":"one two"'*) case "$line" in *'"start":4'*) document=yes ;; esac ;; esac
    project=no; case "$line" in *'"project":"/project"'*) project=yes ;; esac
    value="{\"type\":\"message\",\"text\":\"$document $project\"}""#,
    )?;
    assert_eq!(message(extension.run(&request("plain"))?)?, "no no");
    assert_eq!(message(extension.run(&request("read"))?)?, "yes yes");
    assert_eq!(message(extension.run(&request("edit"))?)?, "yes no");
    let missing = CommandRequest {
        command: "read",
        ..CommandRequest::default()
    };
    assert!(matches!(
        extension.run(&missing),
        Err(ExtensionError::InvalidResponse)
    ));
    Ok(())
}

#[test]
fn only_valid_edits_of_commands_with_edit_access_are_accepted() -> TestResult {
    let editing = |start: usize, end: usize| {
        extension(&format!(
            r#"value='{{"type":"edit_document","edits":[{{"range":{{"start":{start},"end":{end}}},"text":"2"}}],"selection":{{"start":4,"end":5}}}}'"#
        ))
    };
    let extension = editing(4, 7)?;
    assert!(matches!(
        extension.run(&request("edit"))?,
        CommandOutcome::EditDocument { edits, selection: Some(selection) }
            if edits.len() == 1 && selection == (4..5)
    ));
    assert!(matches!(
        extension.run(&request("read")),
        Err(ExtensionError::InvalidResponse)
    ));
    assert!(matches!(
        editing(4, 9)?.run(&request("edit")),
        Err(ExtensionError::Provider(message)) if message.contains("outside the document")
    ));
    Ok(())
}

#[test]
fn every_command_may_open_a_file() -> TestResult {
    let opening = |line: u32| {
        extension(&format!(
            r#"value='{{"type":"open_file","path":"src/a.rs","line":{line}}}'"#
        ))
    };
    assert!(matches!(
        opening(3)?.run(&request("plain"))?,
        CommandOutcome::OpenFile { path, line: Some(3), column: None } if path == "src/a.rs"
    ));
    assert!(opening(0)?.run(&request("plain")).is_err());
    Ok(())
}
