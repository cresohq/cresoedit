use std::error::Error;
use std::net::SocketAddr;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use super::super::test_support::{request, serve};
use super::super::tests::{http_request, pair_device};
use crate::push::send::PushService;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

const PATH: &str = "/api/v1/notifications";

async fn send(
    addr: SocketAddr,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&Value>,
) -> TestResult<(u16, Value)> {
    let body = body.map(Value::to_string);
    let raw = request(method, path, token, body.as_deref());
    let answer = http_request(addr, &raw).await?;
    let status = answer.split(' ').nth(1).ok_or("no status")?.parse()?;
    let (_, body) = answer.split_once("\r\n\r\n").ok_or("no body")?;
    Ok((status, serde_json::from_str(body)?))
}

fn target() -> Value {
    json!({
        "system": "iphone",
        "address": "0f".repeat(32),
        "key": "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8",
        "kinds": { "approvals": true, "errors": true, "finished": true, "pilot": true },
    })
}

#[test]
fn a_phone_turns_its_notifications_on_and_off() -> TestResult {
    serve(true, None, async |addr, bridge| {
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let token = Some(token.as_str());
        let is_on = async || -> TestResult<Option<Value>> {
            let (_, me) = send(addr, "GET", "/api/v1/me", token, None).await?;
            Ok(me.pointer("/notifications/on").cloned())
        };
        assert_eq!(is_on().await?, Some(json!(false)));

        let mut wrong = target();
        if let Some(address) = wrong.get_mut("address") {
            *address = json!("https://example.com");
        }
        let (status, _) = send(addr, "PUT", PATH, token, Some(&wrong)).await?;
        assert_eq!(status, 400);
        for method in ["PUT", "DELETE", "GET"] {
            let body = (method == "PUT").then(target);
            let (status, _) = send(addr, method, PATH, None, body.as_ref()).await?;
            assert_eq!(status, 401, "{method} without a token");
        }
        assert_eq!(is_on().await?, Some(json!(false)));

        let (status, _) = send(addr, "PUT", PATH, token, Some(&target())).await?;
        assert_eq!(status, 200);
        assert_eq!(is_on().await?, Some(json!(true)));
        assert!(bridge.wants_push());
        let (status, _) = send(addr, "DELETE", PATH, token, None).await?;
        assert_eq!(status, 200);
        assert_eq!(is_on().await?, Some(json!(false)));
        assert!(!bridge.wants_push());
        Ok(())
    })
}

#[test]
fn the_computer_fetches_the_key_for_google() -> TestResult {
    serve(true, None, async |addr, bridge| {
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let token = Some(token.as_str());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        bridge.use_push_service(PushService {
            url: format!("http://{}", listener.local_addr()?),
            ..PushService::default()
        });
        for (server, expected) in [
            ("HTTP/1.1 200 OK", (200, json!({ "google_key": "BKey" }))),
            (
                "HTTP/1.1 503 Service Unavailable",
                (
                    503,
                    json!({
                        "error": "The computer cannot reach the server for notifications. Try again later."
                    }),
                ),
            ),
        ] {
            let answers = async {
                let (mut stream, _) = listener.accept().await?;
                let mut asked = [0; 1024];
                let read = stream.read(&mut asked).await?;
                let body = r#"{"google":"BKey"}"#;
                let length = body.len();
                let answer = format!(
                    "{server}\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}"
                );
                stream.write_all(answer.as_bytes()).await?;
                let asked = asked.get(..read).ok_or("nothing asked")?;
                TestResult::Ok(String::from_utf8_lossy(asked).into_owned())
            };
            let (answer, asked) = tokio::join!(send(addr, "GET", PATH, token, None), answers);
            assert_eq!(answer?, expected);
            assert!(asked?.starts_with("GET /v1/key "));
        }
        Ok(())
    })
}
