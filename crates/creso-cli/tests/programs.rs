//! Real processes: `cresocli` in several terminals, the chat manager it starts, and an agent
//! (`agent.sh`). Everything is in a folder of its own.

#![cfg(unix)]

mod support;

use support::*;

#[test]
fn piped_input_ends_with_its_answer_and_its_exit_code() -> TestResult {
    let user = User::new()?;
    let (is_ok, output) = user.pipe(&[], "one\ntwo\n")?;
    assert!(is_ok, "{output}");
    for answer in ["Answer to one", "Answer to two"] {
        assert!(output.contains(answer), "{answer}: {output}");
    }

    let (is_ok, output) = user.pipe(&["--continue"], "ask\n")?;
    assert!(is_ok, "{output}");
    assert!(output.contains("the open request was denied"), "{output}");
    assert_eq!(user.count("answer no"), 1);

    user.write_program("agent", "#!/bin/sh\nexit 3\n")?;
    let (is_ok, output) = user.pipe(&[], "three\n")?;
    assert!(!is_ok, "{output}");
    assert!(output.contains("error: "), "{output}");
    Ok(())
}

#[test]
fn two_terminals_share_a_chat_and_a_question_is_answered_once() -> TestResult {
    let user = User::new()?;
    let mut first = Terminal::open(&user, "project", &[])?;
    first.types("hello")?;
    first.shows("Answer to hello")?;
    // The project is the one of the folder above.
    let mut second = Terminal::open(&user, "project/part", &["--continue"])?;
    second.shows("[connected]")?;
    second.types("ask")?;
    first.shows("[message] ask")?;
    first.shows("[permission required] Run it")?;
    second.shows("[permission required] Run it")?;
    first.types("1")?;
    second.shows("pending prompt closed")?;
    second.shows("Thank you")?;
    first.shows("Thank you")?;
    assert_eq!(user.count("answer yes"), 1);
    Ok(())
}

#[test]
fn a_new_chat_in_a_part_of_a_project_works_there() -> TestResult {
    let user = User::new()?;
    let mut first = Terminal::open(&user, "project", &[])?;
    first.types("hello")?;
    first.shows("Answer to hello")?;
    let mut part = Terminal::open(&user, "project/part", &[])?;
    part.types("here")?;
    part.shows("Answer to here")?;
    let agents = user.log();
    let works_there =
        |line: &&String| line.starts_with("agent ") && line.ends_with("/project/part");
    assert_eq!(agents.iter().filter(works_there).count(), 1, "{agents:?}");
    // It is the last chat of the whole project.
    let (_, output) = user.pipe(&["--continue"], "again\n")?;
    assert!(output.contains("Answer to again"), "{output}");
    part.shows("[message] again")?;
    Ok(())
}

#[test]
fn the_agent_goes_on_when_the_terminal_is_closed() -> TestResult {
    let user = User::new()?;
    let mut terminal = Terminal::open(&user, "project", &[])?;
    terminal.types("slow")?;
    wait_until(|| user.count("prompt slow") == 1)?;
    terminal.types("/quit")?;
    assert!(terminal.ends()?);
    terminal.shows("The agent keeps working. `cresocli --continue`")?;
    let mut again = Terminal::open(&user, "project", &["--continue"])?;
    again.shows("Answer to slow")?;
    again.types("more")?;
    again.shows("Answer to more")
}

#[test]
fn a_killed_manager_loses_no_message_and_repeats_none() -> TestResult {
    let user = User::new()?;
    let mut terminal = Terminal::open(&user, "project", &[])?;
    terminal.types("one")?;
    terminal.shows("Answer to one")?;
    let manager = user.manager().ok_or("no manager")?;
    kill(manager)?;
    terminal.types("two")?;
    terminal.shows("Answer to two")?;
    assert_ne!(user.manager(), Some(manager));

    terminal.types("wait")?;
    wait_until(|| user.count("prompt wait") == 1)?;
    kill(user.manager().ok_or("no manager")?)?;
    terminal.shows("its answer stops here")?;
    terminal.types("three")?;
    terminal.shows("Answer to three")?;
    for prompt in ["one", "two", "wait", "three"] {
        assert_eq!(user.count(&format!("prompt {prompt}")), 1, "{prompt}");
    }
    Ok(())
}

#[test]
fn an_update_waits_for_the_agent_and_the_chat_goes_on() -> TestResult {
    let user = User::new()?;
    let mut terminal = Terminal::open(&user, "project", &[])?;
    terminal.types("slow")?;
    wait_until(|| user.count("prompt slow") == 1)?;
    let old = user.manager().ok_or("no manager")?;
    replace(&user.program())?;
    // The next program is the new version, which waits for the agent as well.
    let mut other = Terminal::open(&user, "project", &["--continue"])?;
    terminal.shows("Answer to slow")?;
    wait_until(|| user.manager().is_some_and(|manager| manager != old))?;
    other.types("two")?;
    other.shows("Answer to two")?;
    terminal.shows("Answer to two")?;
    terminal.types("three")?;
    terminal.shows("Answer to three")?;
    for prompt in ["slow", "two", "three"] {
        assert_eq!(user.count(&format!("prompt {prompt}")), 1, "{prompt}");
    }
    Ok(())
}
