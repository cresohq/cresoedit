use std::error::Error;
use std::net::SocketAddr;

use serde_json::{Value, json};

use super::super::test_support::{request, serve};
use super::super::tests::http_request;
use crate::protocol::{ConnectCall, IntroductionDto, KnownComputerDto, RemoteCommand};
use crate::{ConnectError, RemoteBridge};

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

const PHONE: &str = "phone-0000-0000-0001";
const OTHER: &str = "0123456789abcdef0123456789abcdef";

async fn post(addr: SocketAddr, token: &str, path: &str, body: &Value) -> TestResult<(u16, Value)> {
    let token = Some(token).filter(|token| !token.is_empty());
    let method = if body.is_null() { "GET" } else { "POST" };
    let body = (!body.is_null()).then(|| body.to_string());
    let request = request(method, &format!("/api/v1/{path}"), token, body.as_deref());
    let answer = http_request(addr, &request).await?;
    let status = answer.split(' ').nth(1).ok_or("no status")?.parse()?;
    let (_, body) = answer.split_once("\r\n\r\n").ok_or("no body")?;
    Ok((status, serde_json::from_str(body)?))
}

async fn pair(addr: SocketAddr, bridge: &RemoteBridge) -> TestResult<(String, Value)> {
    let code = bridge.start_pairing()?.code;
    let body = json!({"code": code, "device_label": "P", "client_id": PHONE, "kind": "phone"});
    let (status, answer) = post(addr, "", "pair", &body).await?;
    assert_eq!(status, 200, "{answer}");
    let token = answer.get("token").and_then(Value::as_str);
    Ok((token.ok_or("no token")?.to_owned(), answer))
}

fn code(answer: &(u16, Value)) -> (u16, Option<&str>) {
    (answer.0, answer.1.get("code").and_then(Value::as_str))
}

#[test]
fn a_phone_gets_tickets_and_hands_over_offers() -> TestResult {
    serve(true, None, async |addr, bridge| {
        bridge.set_connect_devices(true);
        bridge.set_known_computers(vec![KnownComputerDto {
            host_id: OTHER.to_owned(),
            name: "Desk".to_owned(),
        }]);
        let (token, paired) = pair(addr, &bridge).await?;
        assert_eq!(paired.get("connects"), Some(&json!(true)));
        let (_, me) = post(addr, &token, "me", &Value::Null).await?;
        assert_eq!(me.get("host_id"), paired.get("host_id"));
        let known = json!({"computers": [{"host_id": OTHER, "name": "Desk"}]});
        assert_eq!(me.get("connect"), Some(&known));

        let wanted = json!({"client_id": OTHER});
        let (status, ticket) = post(addr, &token, "connect/tickets", &wanted).await?;
        assert_eq!(status, 200);
        assert_eq!(ticket.get("host_id"), me.get("host_id"));
        // Another computer would reach itself there.
        assert_eq!(ticket.get("address"), None);

        let commands = bridge.command_receiver();
        let offer = json!({"host_id": OTHER, "name": "Desk", "addresses": ["http://desk:4789"], "ticket": "t"});
        for (answer, expected, ago) in [
            (Ok(true), (200, None), Some(600)),
            (Err(ConnectError::NotReachable), (200, None), None),
            (Err(ConnectError::Removed), (403, Some("removed")), None),
        ] {
            let mut offer = offer.clone();
            if let (Some(ago), Some(offer)) = (ago, offer.as_object_mut()) {
                offer.insert("scanned_ago_secs".into(), json!(ago));
            }
            let asked = post(addr, &token, "connect/offers", &offer);
            let answers = async {
                let Ok(RemoteCommand::Connect(ConnectCall::Offer {
                    offer,
                    scanned_at_secs,
                    reply,
                })) = commands.recv().await
                else {
                    return Err("no offer");
                };
                assert_eq!(offer.host_id, OTHER);
                // Without a word about it, the pairing of the phone counts, which was just now.
                let since = creso_core::clock::unix_secs().saturating_sub(scanned_at_secs);
                assert_eq!(since >= 600, ago.is_some(), "{since}");
                reply.respond(answer);
                Ok(())
            };
            let (asked, answered) = tokio::join!(asked, answers);
            answered?;
            let asked = asked?;
            assert_eq!(code(&asked), expected);
            if expected.0 == 200 {
                assert_eq!(asked.1, json!({"connected": answer == Ok(true)}));
            }
        }

        let join = json!({"host_id": OTHER});
        let asked = post(addr, &token, "connect/join", &join);
        let answers = async {
            let Ok(RemoteCommand::Connect(ConnectCall::Join {
                client_id, reply, ..
            })) = commands.recv().await
            else {
                return Err("nobody joins");
            };
            assert_eq!(client_id, PHONE);
            reply.respond(Ok(IntroductionDto {
                host_id: OTHER.to_owned(),
                name: "Desk".to_owned(),
                addresses: vec!["http://desk:4789".to_owned()],
                ticket: "t".to_owned(),
                invitation: None,
                scanned_ago_secs: None,
            }));
            Ok(())
        };
        let (asked, answered) = tokio::join!(asked, answers);
        answered?;
        assert_eq!(asked?, (200, offer));
        Ok(())
    })
}

#[test]
fn a_device_without_the_right_changes_nothing() -> TestResult {
    serve(true, None, async |addr, bridge| {
        let (token, paired) = pair(addr, &bridge).await?;
        assert_eq!(paired.get("connects"), Some(&json!(false)));
        let wanted = json!({"client_id": OTHER});
        let offer = json!({"host_id": OTHER, "name": "", "addresses": [], "ticket": ""});
        let join = json!({"host_id": OTHER});
        for (on, reason) in [(false, "off"), (true, "not_allowed")] {
            bridge.set_connect_devices(on);
            let (_, me) = post(addr, &token, "me", &Value::Null).await?;
            assert_eq!(me.get("connect"), None);
            for (path, body) in [("tickets", &wanted), ("offers", &offer), ("join", &join)] {
                let answer = post(addr, &token, &format!("connect/{path}"), body).await?;
                assert_eq!(code(&answer), (403, Some(reason)), "{path}");
                let answer = post(addr, "wrong", &format!("connect/{path}"), body).await?;
                assert_eq!(answer.0, 401, "{path}");
            }
        }
        assert!(bridge.command_receiver().is_empty());
        Ok(())
    })
}
