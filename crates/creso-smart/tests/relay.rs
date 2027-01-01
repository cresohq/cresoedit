//! The whole way through our relay and nothing else. `npm run test:app` in `smart-relay/` starts the
//! relay on this computer and runs this.

mod common;

use common::{Computer, Program, TestResult, next, until};
use creso_chats_client::computers::{ComputerEvent, ComputerState, Path};
use creso_chats_client::protocol::{Answer, Batch, Command, Outcome, Reply, ToComputer, ToLogic};
use creso_remote::SmartRelay;

#[test]
#[ignore = "needs the relay: npm run test:app in smart-relay/"]
fn a_reply_comes_through_the_relay_alone_until_the_relay_is_gone() -> TestResult {
    // `RUST_LOG=creso_chats_client=debug` shows why a connection ended.
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_test_writer()
        .try_init();
    let relay = std::env::var("CRESO_TEST_RELAY")?;
    let key = std::env::var("CRESO_TEST_KEY")?;
    let computer = Computer::new(&relay, Some(&key))?;
    until("the relay", || {
        let status = computer.bridge.smart_status()?;
        (status.relay == SmartRelay::Connected).then_some(())
    })?;
    let (address, token) = computer.paired()?;
    assert_eq!(token.only_relay(), Some(false));

    let program = Program::connects(&address, &token.clone().with_only_relay(true))?;
    let caller = computer.greets()?;
    let through = Some(Path::Relay("127.0.0.1".into()));
    assert_eq!(program.path()?, through);
    program.is(&ComputerState::Connected)?;
    // 2 MiB, more than fits in what both sides send without an answer.
    let long = "x".repeat(2 * 1024 * 1024);
    let batch = ToComputer::Changes(Batch {
        number: 1,
        first: true,
        changes: Vec::new(),
        replies: vec![Reply {
            request: 1,
            outcome: Outcome::from(Ok(Answer::Titles(vec![long.clone()]))),
        }],
    });
    program.line.say(ToLogic::Request {
        number: 1,
        command: Command::RefreshCredits,
    });
    next(&caller.incoming)?;
    caller
        .outgoing
        .send_blocking(serde_json::to_string(&batch)?)?;
    let heard = loop {
        match next(&program.events)? {
            ComputerEvent::Said(batch) => break batch,
            ComputerEvent::Path(path) => {
                return Err(format!("another way: {path:?}").into());
            }
            _ => {}
        }
    };
    let reply = heard.replies.into_iter().next().ok_or("no reply")?;
    assert_eq!(reply.outcome, Outcome::from(Ok(Answer::Titles(vec![long]))));

    // The best way again, which here is the straight one.
    drop(program);
    let program = Program::connects(&address, &token)?;
    let _caller = computer.greets()?;
    until("the straight way", || {
        matches!(program.path(), Ok(Some(Path::Lan))).then_some(())
    })?;
    drop(program);

    // Without its relay, nothing else is tried in its place.
    let gone = Program::connects(&address, &token.with_only_relay(true))?;
    let _caller = computer.greets()?;
    assert_eq!(gone.path()?, through);
    stop_relay()?;
    assert_eq!(gone.path()?, None);
    until("the end", || {
        loop {
            match next(&gone.events) {
                Ok(ComputerEvent::State(ComputerState::NotReachable(_))) => return Some(()),
                Ok(ComputerEvent::Path(Some(path))) => {
                    assert_eq!(path, Path::Relay("127.0.0.1".into()));
                }
                Ok(_) => {}
                Err(_) => return None,
            }
        }
    })
}

/// The script waits for this file and stops the relay then.
fn stop_relay() -> TestResult {
    let stop = std::env::var("CRESO_TEST_STOP")?;
    Ok(std::fs::write(stop, "stop")?)
}
