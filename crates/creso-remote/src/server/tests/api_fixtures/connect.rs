//! Automatic connections: what the app sends and what it gets, in the order it happens.

use serde_json::{Value, json};

use super::super::super::test_support::request;
use super::{TestResult, check, http_request, settle, with_desk};
use crate::ConnectError;
use crate::protocol::{ConnectCall, IntroductionDto, KnownComputerDto, RemoteCommand};

const PHONE: &str = "phone-0000-0000-0001";
const OTHER: &str = "0123456789abcdef0123456789abcdef";

fn other() -> IntroductionDto {
    IntroductionDto {
        host_id: OTHER.into(),
        name: "Studio".into(),
        addresses: vec!["http://studio:4789".into(), "http://10.0.0.9:4789".into()],
        ticket: "ticket".into(),
        invitation: Some("CRESO-CONNECT-1.invitation".into()),
        scanned_ago_secs: None,
    }
}

/// Answers like a chat manager whose other computer answers, does not, or was removed.
async fn manage(commands: async_channel::Receiver<RemoteCommand>) {
    let offers = [Ok(true), Ok(false), Err(ConnectError::Removed)];
    let mut offers = offers.into_iter();
    let mut joins = [Ok(other()), Err(ConnectError::NotReachable)].into_iter();
    while let Ok(command) = commands.recv().await {
        match command {
            RemoteCommand::Connect(ConnectCall::Offer { reply, .. }) => {
                reply.respond(offers.next().unwrap_or(Err(ConnectError::Off)));
            }
            RemoteCommand::Connect(ConnectCall::Join { reply, .. }) => {
                reply.respond(joins.next().unwrap_or(Err(ConnectError::Off)));
            }
            _ => {}
        }
    }
}

#[test]
fn api_fixtures_of_connections_are_current() -> TestResult {
    with_desk(|desk| async move {
        desk.bridge.set_connect_devices(true);
        desk.bridge.set_known_computers(vec![KnownComputerDto {
            host_id: OTHER.into(),
            name: "Studio".into(),
        }]);
        let managed = tokio::spawn(manage(desk.bridge.command_receiver()));
        let code = desk.bridge.start_pairing()?.code;
        let pair = json!({"code": "ABCD-EFGH-JKLM", "device_label": "Phone", "client_id": PHONE, "kind": "phone"});
        let offer = json!(IntroductionDto {
            scanned_ago_secs: Some(20),
            ..other()
        });
        let join = json!({"host_id": OTHER});
        let mut token = String::new();
        let mut exchanges = Vec::new();
        for (method, path, body) in [
            ("POST", "/api/v1/pair", pair),
            ("GET", "/api/v1/me", Value::Null),
            (
                "POST",
                "/api/v1/connect/tickets",
                json!({"client_id": OTHER, "scanned_ago_secs": 20}),
            ),
            ("POST", "/api/v1/connect/offers", offer.clone()),
            ("POST", "/api/v1/connect/offers", offer.clone()),
            ("POST", "/api/v1/connect/offers", offer),
            ("POST", "/api/v1/connect/join", join.clone()),
            ("POST", "/api/v1/connect/join", join),
        ] {
            let sent = if body.is_null() {
                String::new()
            } else {
                body.to_string()
            };
            let sent = sent.replace("ABCD-EFGH-JKLM", &code);
            let request = request(
                method,
                path,
                Some(token.as_str()).filter(|token| !token.is_empty()),
                (!sent.is_empty()).then_some(sent.as_str()),
            );
            let answer = http_request(desk.addr, &request).await?;
            let status: u64 = answer.split(' ').nth(1).ok_or("no status")?.parse()?;
            let (_, text) = answer.split_once("\r\n\r\n").ok_or("no body")?;
            let mut answer: Value = serde_json::from_str(text)?;
            if let Some(new) = answer.get("token").and_then(Value::as_str) {
                new.clone_into(&mut token);
            }
            if path.ends_with("/pair") || path.ends_with("/me") || path.ends_with("/tickets") {
                settle(&mut answer);
            }
            if let Some(ticket) = answer.get_mut("ticket") {
                *ticket = json!("ticket");
            }
            exchanges.push(json!({
                "method": method, "path": path, "body": body, "status": status, "answer": answer,
            }));
        }
        managed.abort();
        check("connect.json", &json!({ "exchanges": exchanges }))
    })
}
