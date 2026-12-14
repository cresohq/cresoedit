use std::error::Error;
use std::io::Cursor;

use serde_json::json;

use super::*;

type TestResult = Result<(), Box<dyn Error>>;

#[derive(Default)]
struct Recorder {
    started: Vec<String>,
    released: Vec<Handle>,
    notifier: Option<Notifier>,
    changed: usize,
}

impl Service for &mut Recorder {
    fn start(&mut self, purpose: &str, capabilities: &[String], notifier: Notifier) {
        self.notifier = Some(notifier);
        self.started.push(purpose.to_owned());
        self.started.extend(capabilities.iter().cloned());
    }

    fn call(&mut self, context: &mut Context<'_>, request: Incoming) -> Reply {
        match request.method.as_str() {
            "echo" => Reply::Value(json!({
                "params": request.params,
                "handle": request.handle,
                "revision": request.revision,
            })),
            // Waits until the host cancels this request, which the input below always does.
            "wait" => {
                while !context.is_cancelled() {
                    std::thread::yield_now();
                }
                Reply::Cancelled
            }
            "setting" => Reply::Value(context.settings().get("mode").cloned().unwrap_or_default()),
            "long" => Reply::Error("é".repeat(MAX_MESSAGE)),
            "blank" => Reply::Error("  ".into()),
            "notify" => {
                let queued = self.notifier.as_ref().is_some_and(|notifier| {
                    notifier.refresh("files")
                        && notifier.refresh("files")
                        && !notifier.refresh("Bad")
                });
                Reply::Value(Value::Bool(queued))
            }
            _ => Reply::Error("unknown method".into()),
        }
    }

    fn release(&mut self, handle: Handle) {
        self.released.push(handle);
    }

    fn settings_changed(&mut self, _settings: &crate::settings::Settings) {
        self.changed += 1;
    }
}

fn lines(messages: &[HostMessage]) -> Result<Vec<u8>, serde_json::Error> {
    let mut bytes = Vec::new();
    for message in messages {
        bytes.extend(serde_json::to_vec(message)?);
        bytes.push(b'\n');
    }
    Ok(bytes)
}

fn hello(capabilities: &[&str]) -> HostMessage {
    HostMessage::Hello {
        api_version: VERSION,
        purpose: "documents".into(),
        capabilities: capabilities.iter().map(|&name| name.to_owned()).collect(),
        settings: crate::settings::Settings::new(),
    }
}

fn request(id: u64, method: &str) -> HostMessage {
    HostMessage::Request {
        id,
        method: method.into(),
        deadline_ms: 60_000,
        handle: None,
        revision: None,
        params: Value::Null,
    }
}

fn run(
    input: &[HostMessage],
    service: &mut Recorder,
) -> Result<Vec<ExtensionMessage>, Box<dyn Error>> {
    let mut output = Vec::new();
    serve_io(
        Cursor::new(lines(input)?),
        &mut output,
        &["documents", "search"],
        service,
    )?;
    let mut replies = Vec::new();
    for line in output
        .split(|&byte| byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        replies.push(serde_json::from_slice(line)?);
    }
    Ok(replies)
}

#[test]
fn negotiates_dispatches_in_order_and_releases_handles() -> TestResult {
    let mut service = Recorder::default();
    let replies = run(
        &[
            hello(&["search", "agents", "search", "documents"]),
            HostMessage::Request {
                id: 1,
                method: "echo".into(),
                deadline_ms: 1000,
                handle: Some(Handle(7)),
                revision: Some(3),
                params: json!({"q": "x"}),
            },
            HostMessage::Release { handle: Handle(7) },
            request(2, "missing"),
            HostMessage::Shutdown,
            request(3, "echo"),
        ],
        &mut service,
    )?;
    assert_eq!(
        replies,
        vec![
            ExtensionMessage::Ready {
                api_version: VERSION,
                capabilities: vec!["search".into(), "documents".into()],
            },
            ExtensionMessage::Result {
                id: 1,
                value: json!({"params": {"q": "x"}, "handle": 7, "revision": 3}),
            },
            ExtensionMessage::Error {
                id: 2,
                message: "unknown method".into(),
            },
        ]
    );
    assert_eq!(service.started, ["documents", "search", "documents"]);
    assert_eq!(service.released, [Handle(7)]);
    Ok(())
}

#[test]
fn cancels_running_and_queued_requests_and_ignores_unknown_ids() -> TestResult {
    let replies = run(
        &[
            hello(&[]),
            request(1, "wait"),
            request(2, "echo"),
            HostMessage::Cancel { id: 99 },
            HostMessage::Cancel { id: 2 },
            HostMessage::Cancel { id: 1 },
            request(3, "long"),
            HostMessage::Request {
                id: 4,
                method: "blank".into(),
                deadline_ms: u64::MAX,
                handle: None,
                revision: None,
                params: Value::Null,
            },
        ],
        &mut Recorder::default(),
    )?;
    assert!(
        matches!(replies.first(), Some(ExtensionMessage::Ready { capabilities, .. }) if capabilities.is_empty())
    );
    assert_eq!(replies.get(1), Some(&ExtensionMessage::Cancelled { id: 1 }));
    assert_eq!(replies.get(2), Some(&ExtensionMessage::Cancelled { id: 2 }));
    let Some(ExtensionMessage::Error { id: 3, message }) = replies.get(3) else {
        return Err("long error missing".into());
    };
    assert!(message.len() <= MAX_MESSAGE && message.chars().all(|c| c == 'é'));
    let Some(ExtensionMessage::Error { id: 4, message }) = replies.get(4) else {
        return Err("blank error missing".into());
    };
    assert_eq!(message, "The extension reported an error");
    assert_eq!(replies.len(), 5);
    Ok(())
}

#[test]
fn rejects_wrong_version_missing_hello_and_oversized_lines() -> TestResult {
    let mut service = Recorder::default();
    let wrong = HostMessage::Hello {
        api_version: VERSION + 1,
        purpose: "documents".into(),
        capabilities: vec!["documents".into()],
        settings: crate::settings::Settings::new(),
    };
    let mut output = Vec::new();
    let result = serve_io(
        Cursor::new(lines(&[wrong, request(1, "echo")])?),
        &mut output,
        &["documents"],
        &mut service,
    );
    assert!(result.is_err());
    // The reply names the extension's version and no capabilities, so the host can explain why.
    let ready: ExtensionMessage = serde_json::from_slice(output.trim_ascii_end())?;
    assert_eq!(
        ready,
        ExtensionMessage::Ready {
            api_version: VERSION,
            capabilities: Vec::new()
        }
    );
    assert_eq!(service.started.len(), 0);

    assert!(run(&[request(1, "echo")], &mut service).is_err());
    let mut huge = lines(&[hello(&[])])?;
    huge.extend(std::iter::repeat_n(b' ', MAX_LINE + 1));
    let result = serve_io(Cursor::new(huge), Vec::new(), &[], &mut service);
    assert!(result.is_err());
    Ok(())
}

#[test]
fn names_follow_the_documented_alphabet() {
    assert!(valid_name("documents.search-2"));
    for name in [
        "",
        "Docs",
        "2docs",
        "docs/",
        "a b",
        &"a".repeat(MAX_NAME + 1),
    ] {
        assert!(!valid_name(name), "{name}");
    }
}

#[test]
fn refresh_requests_are_written_after_the_answer_and_deduplicated() -> TestResult {
    let replies = run(
        &[hello(&[]), request(1, "notify")],
        &mut Recorder::default(),
    )?;
    assert_eq!(
        replies.get(1..),
        Some(
            &[
                ExtensionMessage::Result {
                    id: 1,
                    value: Value::Bool(true),
                },
                ExtensionMessage::Refresh {
                    view: "files".into(),
                },
            ][..]
        )
    );
    Ok(())
}

#[test]
fn settings_arrive_with_hello_and_change_in_order() -> TestResult {
    let settings = |mode: &str| {
        let mut settings = crate::settings::Settings::new();
        settings.insert("mode", json!(mode));
        settings
    };
    let HostMessage::Hello {
        api_version,
        purpose,
        capabilities,
        ..
    } = hello(&["documents"])
    else {
        return Err("expected hello".into());
    };
    let mut service = Recorder::default();
    let replies = run(
        &[
            HostMessage::Hello {
                api_version,
                purpose,
                capabilities,
                settings: settings("slow"),
            },
            request(1, "setting"),
            HostMessage::SettingsChanged {
                settings: settings("fast"),
            },
            request(2, "setting"),
        ],
        &mut service,
    )?;
    let values: Vec<_> = replies
        .iter()
        .filter_map(|reply| match reply {
            ExtensionMessage::Result { value, .. } => Some(value.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(values, vec![json!("slow"), json!("fast")]);
    assert_eq!(service.changed, 1);
    // A hello without settings (an older host) still decodes.
    let old: HostMessage = serde_json::from_str(
        r#"{"type":"hello","api_version":1,"purpose":"x","capabilities":[]}"#,
    )?;
    assert!(matches!(old, HostMessage::Hello { settings, .. } if settings.is_empty()));
    Ok(())
}
