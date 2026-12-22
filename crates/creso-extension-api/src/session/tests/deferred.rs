//! Answers and messages that leave the session outside of a running request.

use std::io::{BufRead, BufReader, PipeReader, PipeWriter, Write};
use std::sync::mpsc;
use std::thread::JoinHandle;

use super::*;
use crate::extension::{EVENT_CAPABILITY, Effect, Event};
use crate::language::{self, Report};

/// Hands every responder and the notifier to the test.
struct Later {
    responders: mpsc::Sender<Responder>,
    notifier: mpsc::Sender<Notifier>,
}

impl Service for Later {
    fn start(&mut self, _: &str, _: &[String], notifier: Notifier) {
        let _ = self.notifier.send(notifier);
    }

    fn call(&mut self, context: &mut Context<'_>, request: Incoming) -> Reply {
        match request.method.as_str() {
            "later" => {
                let Some(responder) = context.defer() else {
                    return Reply::Error("already deferred".into());
                };
                if context.defer().is_some() {
                    return Reply::Error("deferred twice".into());
                }
                let _ = self.responders.send(responder);
                Reply::Deferred
            }
            // Deferred, but answered at once: the responder is useless.
            "both" => {
                if let Some(responder) = context.defer() {
                    let _ = self.responders.send(responder);
                }
                Reply::Value(json!("now"))
            }
            "forgotten" => Reply::Deferred,
            // The cancellation arrives before the service returns.
            "cancelled" => {
                if let Some(responder) = context.defer() {
                    let _ = self.responders.send(responder);
                }
                while !context.is_cancelled() {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                Reply::Deferred
            }
            _ => Reply::Value(Value::Null),
        }
    }

    fn event(&mut self, _: &mut Context<'_>, event: Event) -> Reply {
        match event {
            Event::Command { id, .. } if id == "hello" => {
                Effect::Message { text: "Hi".into() }.into()
            }
            _ => Effect::Error {
                message: "Unknown".into(),
            }
            .into(),
        }
    }
}

/// A session on pipes, so the test decides when each message arrives.
struct Live {
    input: PipeWriter,
    output: BufReader<PipeReader>,
    responders: mpsc::Receiver<Responder>,
    notifier: Notifier,
    ready: ExtensionMessage,
    served: JoinHandle<std::io::Result<()>>,
}

const SUPPORTED: [&str; 2] = [language::PUBLISH_CAPABILITY, EVENT_CAPABILITY];

fn live(version: u32, capabilities: &[&str]) -> Result<Live, Box<dyn Error>> {
    let (host_input, mut input) = std::io::pipe()?;
    let (output, extension_output) = std::io::pipe()?;
    let (responders, received) = mpsc::channel();
    let (notifier, notifiers) = mpsc::channel();
    let service = Later {
        responders,
        notifier,
    };
    let served =
        std::thread::spawn(move || serve_io(host_input, extension_output, &SUPPORTED, service));
    let HostMessage::Hello {
        purpose,
        capabilities,
        settings,
        ..
    } = hello(capabilities)
    else {
        return Err("expected hello".into());
    };
    input.write_all(&lines(&[HostMessage::Hello {
        api_version: version,
        purpose,
        capabilities,
        settings,
    }])?)?;
    let mut output = BufReader::new(output);
    let ready = read(&mut output)?;
    Ok(Live {
        input,
        output,
        responders: received,
        notifier: notifiers.recv()?,
        ready,
        served,
    })
}

fn read(output: &mut impl BufRead) -> Result<ExtensionMessage, Box<dyn Error>> {
    let mut line = String::new();
    output.read_line(&mut line)?;
    Ok(serde_json::from_str(&line)?)
}

impl Live {
    fn send(&mut self, messages: &[HostMessage]) -> TestResult {
        Ok(self.input.write_all(&lines(messages)?)?)
    }

    fn read(&mut self) -> Result<ExtensionMessage, Box<dyn Error>> {
        read(&mut self.output)
    }

    fn close(self) -> TestResult {
        drop(self.input);
        self.served.join().map_err(|_| "the session panicked")??;
        Ok(())
    }
}

fn result(id: u64, value: Value) -> ExtensionMessage {
    ExtensionMessage::Result { id, value }
}

#[test]
fn deferred_answers_come_in_any_order_and_leave_the_session_free() -> TestResult {
    let mut live = live(VERSION, &[])?;
    live.send(&[request(1, "later"), request(2, "later"), request(3, "now")])?;
    assert_eq!(live.read()?, result(3, Value::Null));
    let (mut first, second) = (live.responders.recv()?, live.responders.recv()?);
    assert_eq!((first.id(), second.id()), (1, 2));
    second.reply(Reply::Value(json!("second")));
    assert_eq!(live.read()?, result(2, json!("second")));
    assert!(first.progress("Searching", Some(50), true)?);
    assert!(matches!(
        live.read()?,
        ExtensionMessage::Progress { id: 1, .. }
    ));
    first.reply(Reply::Value(json!("first")));
    assert_eq!(live.read()?, result(1, json!("first")));
    live.close()
}

#[test]
fn every_deferred_request_gets_exactly_one_answer() -> TestResult {
    let mut live = live(VERSION, &[])?;
    // A cancelled one is answered at once, and its late answer is ignored.
    live.send(&[request(1, "later")])?;
    let cancelled = live.responders.recv()?;
    assert!(!cancelled.is_cancelled());
    live.send(&[HostMessage::Cancel { id: 1 }])?;
    assert_eq!(live.read()?, ExtensionMessage::Cancelled { id: 1 });
    assert!(cancelled.is_cancelled());
    cancelled.reply(Reply::Value(json!("late")));
    // A dropped responder reports an error.
    live.send(&[request(2, "later")])?;
    drop(live.responders.recv()?);
    assert!(matches!(
        live.read()?,
        ExtensionMessage::Error { id: 2, .. }
    ));
    // An immediate answer wins over the responder.
    live.send(&[request(3, "both")])?;
    assert_eq!(live.read()?, result(3, json!("now")));
    live.responders.recv()?.reply(Reply::Value(json!("late")));
    // Deferring without a responder is an error.
    live.send(&[request(4, "forgotten"), request(5, "now")])?;
    assert!(matches!(
        live.read()?,
        ExtensionMessage::Error { id: 4, .. }
    ));
    assert_eq!(live.read()?, result(5, Value::Null));
    live.close()
}

#[test]
fn a_cancellation_during_the_deferring_call_counts() -> TestResult {
    let mut live = live(VERSION, &[])?;
    live.send(&[request(1, "cancelled"), HostMessage::Cancel { id: 1 }])?;
    assert_eq!(live.read()?, ExtensionMessage::Cancelled { id: 1 });
    let responder = live.responders.recv()?;
    assert!(responder.is_cancelled());
    responder.reply(Reply::Value(json!("late")));
    live.send(&[request(2, "now")])?;
    assert_eq!(live.read()?, result(2, Value::Null));
    live.close()
}

#[test]
fn a_shutdown_abandons_deferred_requests() -> TestResult {
    let mut live = live(VERSION, &[])?;
    live.send(&[request(1, "later"), HostMessage::Shutdown])?;
    let responder = live.responders.recv()?;
    live.served.join().map_err(|_| "the session panicked")??;
    assert!(responder.is_cancelled());
    responder.reply(Reply::Cancelled);
    assert_eq!(live.output.fill_buf()?.len(), 0);
    Ok(())
}

#[test]
fn notifications_need_their_capability_and_a_size_limit() -> TestResult {
    let mut supported = live(VERSION, &[language::PUBLISH_CAPABILITY])?;
    let notifier = &supported.notifier;
    assert!(notifier.supports(language::PUBLISH_CAPABILITY));
    assert!(!notifier.supports(EVENT_CAPABILITY));
    assert!(!notifier.notify(EVENT_CAPABILITY, None, None, &1));
    let huge = "x".repeat(MAX_NOTIFY);
    assert!(!notifier.notify(language::PUBLISH_CAPABILITY, None, None, &huge));
    assert!(notifier.publish(Handle(4), 9, &Report::default()));
    assert_eq!(
        supported.read()?,
        ExtensionMessage::Notify {
            method: language::PUBLISH_CAPABILITY.into(),
            handle: Some(Handle(4)),
            revision: Some(9),
            params: serde_json::to_value(Report::default())?,
        }
    );
    supported.close()?;

    let unsupported = live(VERSION, &[])?;
    let sent = unsupported
        .notifier
        .publish(Handle(4), 9, &Report::default());
    assert!(!sent);
    unsupported.close()
}

#[test]
fn a_newer_host_is_served_with_the_own_version() -> TestResult {
    let mut live = live(VERSION + 1, &["search", EVENT_CAPABILITY])?;
    assert_eq!(
        live.ready,
        ExtensionMessage::Ready {
            api_version: VERSION,
            capabilities: vec![EVENT_CAPABILITY.into()],
        }
    );
    // Messages this SDK does not know are skipped, malformed known ones are not.
    live.input
        .write_all(b"{\"type\":\"telepathy\",\"thought\":1}\n")?;
    live.send(&[request(1, "now")])?;
    assert_eq!(live.read()?, result(1, Value::Null));
    live.input.write_all(b"{\"type\":\"request\"}\n")?;
    assert!(live.close().is_err());
    Ok(())
}

#[test]
fn events_reach_the_service_and_effects_answer_them() -> TestResult {
    let mut live = live(VERSION, &[EVENT_CAPABILITY])?;
    let event = |id: u64, params: Value| HostMessage::Request {
        id,
        method: EVENT_CAPABILITY.into(),
        deadline_ms: 1_000,
        handle: None,
        revision: None,
        params,
    };
    let command = |id: &str| serde_json::to_value(Event::command(id));
    live.send(&[
        event(1, command("hello")?),
        event(2, command("other")?),
        event(3, json!({"type": "telepathy"})),
    ])?;
    assert_eq!(
        live.read()?,
        result(1, json!({"type": "message", "text": "Hi"}))
    );
    assert_eq!(
        live.read()?,
        ExtensionMessage::Error {
            id: 2,
            message: "Unknown".into()
        }
    );
    assert!(matches!(
        live.read()?,
        ExtensionMessage::Error { id: 3, .. }
    ));
    live.close()
}

#[test]
fn every_host_message_kind_is_known() -> TestResult {
    let messages = [
        hello(&[]),
        request(1, "x"),
        HostMessage::Cancel { id: 1 },
        HostMessage::SettingsChanged {
            settings: crate::settings::Settings::new(),
        },
        HostMessage::Answer {
            answer: crate::dialog::Answer {
                token: "t".into(),
                response: crate::dialog::Response::Cancelled,
            },
        },
        HostMessage::Release { handle: Handle(1) },
        HostMessage::Shutdown,
    ];
    for message in &messages {
        // Fails to compile when a kind is added without extending this test.
        match message {
            HostMessage::Hello { .. }
            | HostMessage::Request { .. }
            | HostMessage::Cancel { .. }
            | HostMessage::SettingsChanged { .. }
            | HostMessage::Answer { .. }
            | HostMessage::Release { .. }
            | HostMessage::Shutdown => {}
        }
        let kind = serde_json::to_value(message)?;
        let kind = kind.get("type").and_then(Value::as_str).ok_or("no type")?;
        assert!(serve::HOST_MESSAGES.contains(&kind), "{kind}");
    }
    assert_eq!(messages.len(), serve::HOST_MESSAGES.len());
    Ok(())
}
