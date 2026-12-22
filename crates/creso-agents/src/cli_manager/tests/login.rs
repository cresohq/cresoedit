use std::error::Error;
use std::time::Instant;

use super::*;
use crate::test_support::write_script;

/// Only ends a test that hangs. macOS scans a new script before its first start, which can take
/// over ten seconds on a busy machine.
const EVENT_DEADLINE: Duration = Duration::from_mins(1);

#[test]
fn antigravity_passes_the_callback_to_the_running_cli() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let (sender, events) = start_login(temp.path())?;
    await_prompt(&events)?;
    sender.try_send(String::from(
        "https://example.test/callback?code=example&state=test",
    ))?;
    assert!(matches!(
        next_event(&events)?,
        CliTaskEvent::Finished { success: true, .. }
    ));
    Ok(())
}

#[test]
fn dropping_the_login_input_cancels_the_cli() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let (sender, events) = start_login(temp.path())?;
    await_prompt(&events)?;
    drop(sender);
    assert!(matches!(
        next_event(&events)?,
        CliTaskEvent::Finished { success: false, .. }
    ));
    Ok(())
}

fn start_login(
    dir: &Path,
) -> Result<(Sender<String>, async_channel::Receiver<CliTaskEvent>), Box<dyn Error>> {
    let binary = dir.join("fake agy");
    write_script(
        &binary,
        r#"#!/bin/sh
[ "$1" = acp ] && [ "$2" = --login ] || exit 1
echo 'Open https://example.test/sign-in'
IFS= read -r callback || exit 1
[ "$callback" = 'https://example.test/callback?code=example&state=test' ]
"#,
    )?;
    let (tx, rx) = async_channel::unbounded();
    let AccountLogin::Code(sender) = spawn_account_login(
        ProviderId::Antigravity,
        &binary,
        None,
        Some(binary.clone()),
        tx,
    )?
    else {
        return Err("Antigravity login needs a code sender".into());
    };
    Ok((sender, rx))
}

fn await_prompt(events: &async_channel::Receiver<CliTaskEvent>) -> Result<(), Box<dyn Error>> {
    assert!(matches!(next_event(events)?, CliTaskEvent::LogLine { .. }));
    assert!(matches!(
        next_event(events)?,
        CliTaskEvent::LogLine { line, .. } if line == "Open https://example.test/sign-in"
    ));
    Ok(())
}

fn next_event(
    events: &async_channel::Receiver<CliTaskEvent>,
) -> Result<CliTaskEvent, Box<dyn Error>> {
    let deadline = Instant::now() + EVENT_DEADLINE;
    loop {
        match events.try_recv() {
            Ok(event) => return Ok(event),
            Err(async_channel::TryRecvError::Empty) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(err) => return Err(err.into()),
        }
    }
}
