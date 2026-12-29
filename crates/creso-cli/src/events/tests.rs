use std::io;

use creso_agents::ToolCallStatus;

use super::Printer;
use crate::client::Delta;
use crate::client::testing::{permission, plan};
use crate::prompts::{PendingPrompt, PromptQueue};

fn text(text: &str) -> Delta {
    Delta::Text(text.to_owned())
}

fn tool(call_id: &str, label: &str, status: ToolCallStatus) -> Delta {
    Delta::Tool {
        call_id: call_id.to_owned(),
        label: label.to_owned(),
        status,
    }
}

fn printed(deltas: &[Delta]) -> io::Result<String> {
    let mut printer = Printer::default();
    let mut out = Vec::new();
    for delta in deltas {
        printer.say(delta, &mut out)?;
    }
    printer.end_turn(&mut out)?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

#[test]
fn an_answer_streams_without_control_characters() -> io::Result<()> {
    let answer = [
        text("Hello \x1b[32m"),
        text("world\x1b[0m"),
        Delta::Thinking(String::from("hm")),
        text("\n\nDone"),
    ];
    assert_eq!(printed(&answer)?, "Hello world\n[thinking] hm\nDone\n");
    Ok(())
}

#[test]
fn what_others_wrote_is_marked() -> io::Result<()> {
    let deltas = [
        text("Half"),
        Delta::User(String::from("Stop\nnow\n")),
        Delta::Note(String::from("Interrupted")),
    ];
    assert_eq!(
        printed(&deltas)?,
        "Half\n[message] Stop\nnow\n[notice] Interrupted\n"
    );
    Ok(())
}

#[test]
fn a_tool_is_printed_when_its_label_or_status_changed() -> io::Result<()> {
    use ToolCallStatus::{Completed, Failed, Running};
    let calls = [
        tool("t0", "", Running),
        tool("t1", "Run tests", Running),
        tool("t2", "Read file", Running),
        tool("t1", "", Running),
        tool("t1", "", Failed),
        tool("t2", "", Completed),
    ];
    assert_eq!(
        printed(&calls)?,
        "[tool:running] Run tests\n[tool:running] Read file\n[tool:failed] Run tests\n[tool:done] Read file\n"
    );
    Ok(())
}

#[test]
fn output_waits_until_the_open_prompt_is_answered() -> io::Result<()> {
    let mut printer = Printer::default();
    let mut prompts = PromptQueue::default();
    let mut out = Vec::new();
    let request = || PendingPrompt::Permission(permission("p1", "Delete"));
    let synced = prompts.sync(vec![request()]);
    printer.follow(&synced, &prompts, &mut out)?;
    let shown = out.len();
    printer.say(&text("[permission required] fake"), &mut out)?;
    assert_eq!(out.len(), shown);

    // An answer from elsewhere closes it.
    let synced = prompts.sync(Vec::new());
    printer.follow(&synced, &prompts, &mut out)?;
    printer.say(&text("end"), &mut out)?;
    let out = String::from_utf8_lossy(&out);
    assert!(out.contains("pending prompt closed"), "{out}");
    let fake = out.find("] fake");
    assert!(fake.is_some() && fake < out.find("prompt closed"), "{out}");
    assert!(out.ends_with("end"), "{out}");
    Ok(())
}

#[test]
fn a_line_of_the_program_shows_the_open_request_again() -> io::Result<()> {
    let mut printer = Printer::default();
    let mut prompts = PromptQueue::default();
    let mut out = Vec::new();
    let plan = PendingPrompt::Plan(plan("plan", "Refactor"));
    let synced = prompts.sync(vec![plan]);
    printer.follow(&synced, &prompts, &mut out)?;
    printer.say(&text("held"), &mut out)?;
    out.clear();
    printer.line("[error] no network", &prompts, &mut out)?;
    let shown = String::from_utf8_lossy(&out);
    assert!(shown.starts_with("held\n[error] no network\n"), "{shown}");
    assert!(shown.ends_with("Accept plan? [y/N]: "), "{shown}");

    printer.say(&text("last"), &mut out)?;
    printer.finish(&mut out)?;
    assert!(String::from_utf8_lossy(&out).ends_with("last\n"));
    Ok(())
}
