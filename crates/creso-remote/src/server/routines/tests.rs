//! The endpoints that change routines: who may use them, what reaches the desktop, and how its
//! answers look to a phone.

use std::net::SocketAddr;

use serde_json::{Value, json};

use super::super::tests::{http_request, pair_device};
use crate::{
    RemoteBridge, RemoteCommand, RemoteServerConfig, RemoteServerHandle, RoutineAction,
    RoutineAnswer, RoutineError,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const LIST: &str = "/api/v1/workspaces/ws-1/routines";

fn create_body() -> Value {
    json!({
        "request_id": "abc", "name": "Triage", "prompt": "Go", "provider": "claude",
        "schedule": {"repeat": "daily", "time": "08:00"}, "folder": "project", "catch_up": true
    })
}

fn edit_body() -> Value {
    let mut body = create_body();
    if let Some(fields) = body.as_object_mut() {
        fields.insert(String::from("version"), json!("v1"));
    }
    body
}

/// Every endpoint, and whether it starts work.
fn endpoints() -> Vec<(&'static str, String, Value, bool)> {
    let one = format!("{LIST}/r1");
    let run = json!({"request_id": "abc"});
    vec![
        ("GET", format!("{LIST}/new"), Value::Null, false),
        ("GET", one.clone(), Value::Null, false),
        ("POST", LIST.to_owned(), create_body(), true),
        ("PUT", one.clone(), edit_body(), true),
        ("DELETE", one.clone(), Value::Null, false),
        ("POST", format!("{one}/run"), run, true),
        ("POST", format!("{one}/stop"), Value::Null, false),
        ("POST", format!("{one}/pause"), Value::Null, false),
        ("POST", format!("{one}/resume"), Value::Null, true),
    ]
}

struct Phone {
    addr: SocketAddr,
    bridge: RemoteBridge,
    token: String,
}

impl Phone {
    /// Status and body of a request sent with `headers`.
    async fn raw(
        &self,
        headers: &str,
        method: &str,
        path: &str,
        body: &Value,
    ) -> TestResult<(u16, Value)> {
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\n{headers}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let response = http_request(self.addr, &request).await?;
        let status = response.split(' ').nth(1).ok_or("no status")?.parse()?;
        let (_, body) = response.split_once("\r\n\r\n").ok_or("no body")?;
        Ok((status, serde_json::from_str(body).unwrap_or(Value::Null)))
    }

    fn auth(&self) -> String {
        format!("Authorization: Bearer {}\r\n", self.token)
    }

    /// Sends a request while the desktop gives `answer`; also returns what the desktop got.
    async fn ask(
        &self,
        method: &str,
        path: &str,
        body: &Value,
        answer: Result<RoutineAnswer, RoutineError>,
    ) -> TestResult<(u16, Value, Option<RoutineAction>)> {
        let commands = self.bridge.command_receiver();
        let auth = self.auth();
        let mut request = std::pin::pin!(self.raw(&auth, method, path, body));
        let mut seen = None;
        loop {
            tokio::select! {
                response = &mut request => {
                    let (status, body) = response?;
                    return Ok((status, body, seen));
                }
                command = commands.recv() => {
                    if let RemoteCommand::Routine { workspace_id, action, reply } = command? {
                        assert_eq!(workspace_id, "ws-1");
                        seen = Some(action);
                        reply.respond(answer.clone());
                    }
                }
            }
        }
    }
}

fn with_phone<F>(allow_approvals: bool, test: F) -> TestResult
where
    F: AsyncFnOnce(Phone) -> TestResult,
{
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), allow_approvals);
    let config = RemoteServerConfig {
        bind_addr: String::from("127.0.0.1"),
        port: 0,
        public_url: None,
    };
    let handle = RemoteServerHandle::start(&config, bridge.clone())?;
    let addr = handle.bound_addr();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(async {
        let (_, token) = pair_device(addr, &bridge, "").await?;
        test(Phone {
            addr,
            bridge,
            token,
        })
        .await
    });
    handle.stop();
    result
}

#[test]
fn strangers_and_foreign_pages_reach_nothing() -> TestResult {
    with_phone(true, async |phone| {
        let foreign = format!("{}Origin: https://evil.example\r\n", phone.auth());
        for (method, path, body, _) in endpoints() {
            let (status, _) = phone.raw("", method, &path, &body).await?;
            assert_eq!(status, 401, "{method} {path}");
            if method != "GET" {
                let (status, _) = phone.raw(&foreign, method, &path, &body).await?;
                assert_eq!(status, 403, "{method} {path}");
            }
        }
        assert!(phone.bridge.command_receiver().try_recv().is_err());
        Ok(())
    })
}

#[test]
fn without_remote_approvals_work_can_only_be_ended() -> TestResult {
    with_phone(false, async |phone| {
        for (method, path, body, starts_work) in endpoints() {
            let done = Ok(RoutineAnswer::Done);
            let (status, answer, seen) = phone.ask(method, &path, &body, done).await?;
            if starts_work {
                assert_eq!(status, 403, "{method} {path}");
                assert!(answer.get("error").is_some());
                assert_eq!(seen, None, "{method} {path}");
            } else {
                assert_eq!(status, 200, "{method} {path}");
                assert!(seen.is_some(), "{method} {path}");
            }
        }
        Ok(())
    })
}

#[test]
fn requests_reach_the_desktop_as_the_action_they_name() -> TestResult {
    with_phone(true, async |phone| {
        let id = || String::from("r1");
        let request_id = String::from("abc");
        let expected = [
            RoutineAction::NewForm,
            RoutineAction::EditForm { id: id() },
            RoutineAction::Create(Box::new(serde_json::from_value(create_body())?)),
            RoutineAction::Edit {
                id: id(),
                request: Box::new(serde_json::from_value(edit_body())?),
            },
            RoutineAction::Delete { id: id() },
            RoutineAction::Run {
                id: id(),
                request_id,
            },
            RoutineAction::Stop { id: id() },
            RoutineAction::Pause { id: id() },
            RoutineAction::Resume { id: id() },
        ];
        for ((method, path, body, _), expected) in endpoints().into_iter().zip(expected) {
            let saved = Ok(RoutineAnswer::Saved { id: id() });
            let (status, answer, seen) = phone.ask(method, &path, &body, saved).await?;
            assert_eq!((status, seen), (200, Some(expected)), "{method} {path}");
            assert_eq!(answer, json!({"ok": true, "id": "r1"}));
        }
        Ok(())
    })
}

#[test]
fn the_desktops_reasons_reach_the_phone() -> TestResult {
    with_phone(true, async |phone| {
        let reasons = [
            (RoutineError::Off, 409, "off"),
            (RoutineError::Loading, 409, "loading"),
            (RoutineError::Unreadable, 409, "unreadable"),
            (RoutineError::Gone, 404, "gone"),
            (RoutineError::NotSaved, 500, "not_saved"),
            (RoutineError::Changed, 409, "changed"),
            (RoutineError::NeedsConfirmation, 409, "confirm_full_auto"),
            (RoutineError::Running, 409, "running"),
            (RoutineError::Invalid(String::from("No.")), 400, "invalid"),
        ];
        for (reason, status, code) in reasons {
            let message = reason.message().to_owned();
            let (got, answer, _) = phone.ask("POST", LIST, &create_body(), Err(reason)).await?;
            assert_eq!(got, status, "{code}");
            assert_eq!(answer, json!({"error": message, "code": code}));
        }
        Ok(())
    })
}

#[test]
fn creating_and_running_need_a_request_id() -> TestResult {
    with_phone(true, async |phone| {
        for (path, mut body) in [
            (LIST.to_owned(), create_body()),
            (format!("{LIST}/r1/run"), json!({})),
        ] {
            for id in [String::from(" "), "x".repeat(129)] {
                let fields = body.as_object_mut().ok_or("no object")?;
                fields.insert(String::from("request_id"), json!(id));
                let done = Ok(RoutineAnswer::Done);
                let (status, _, seen) = phone.ask("POST", &path, &body, done).await?;
                assert_eq!((status, seen), (400, None), "{path}");
            }
        }
        Ok(())
    })
}
