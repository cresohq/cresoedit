//! Dictating from a phone against a running server; the test plays the desktop.

use std::error::Error;
use std::net::SocketAddr;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use super::answer_timeout;
use crate::protocol::{DICTATION_BODY_LIMIT, Dictation, DictationError, RemoteCommand};
use crate::relay::Pcm;
use crate::server::test_support::{request, serve};
use crate::server::tests::{http_request, pair_device};
use crate::{DictationReply, RemoteBridge};

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

const WAIT: Duration = Duration::from_secs(60);

/// Sends `sound` as a recording and returns the answer.
async fn dictate(addr: SocketAddr, token: &str, sound: &[u8]) -> TestResult<String> {
    let mut stream = TcpStream::connect(addr).await?;
    let head = format!(
        "POST /api/v1/dictation HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        sound.len()
    );
    stream.write_all(head.as_bytes()).await?;
    // A refused recording is not read to its end.
    let _ = stream.write_all(sound).await;
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer).await;
    Ok(String::from_utf8(answer)?)
}

async fn asked(bridge: &RemoteBridge) -> TestResult<(Dictation, DictationReply)> {
    match tokio::time::timeout(WAIT, bridge.command_receiver().recv()).await?? {
        RemoteCommand::Dictate { what, reply } => Ok((what, reply)),
        other => Err(format!("{other:?}").into()),
    }
}

#[test]
fn a_recording_becomes_text() -> TestResult {
    serve(false, None, async |addr, bridge| {
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let me = request("GET", "/api/v1/me", Some(&token), None);
        let me = http_request(addr, &me).await?;
        assert!(me.contains(r#""dictation":true"#), "{me}");
        assert!(me.contains(r#""dictation_seconds":600"#), "{me}");

        let prepare = request("POST", "/api/v1/dictation/prepare", Some(&token), None);
        let (response, wanted) = tokio::join!(http_request(addr, &prepare), async {
            let (what, reply) = asked(&bridge).await?;
            reply.respond(Ok(String::new()));
            TestResult::Ok(what)
        });
        assert_eq!(wanted?, Dictation::Prepare);
        assert!(response?.starts_with("HTTP/1.1 200"));

        // More than any other route takes.
        let mut sound = vec![7; 10 * 60 * 32_000];
        // The last word.
        if let Some(end) = sound.last_chunk_mut() {
            *end = [1, 2, 3, 4];
        }
        let (response, wanted) = tokio::join!(dictate(addr, &token, &sound), async {
            let (what, reply) = asked(&bridge).await?;
            reply.respond(Ok(String::from("Größer bitte")));
            TestResult::Ok(what)
        });
        let wanted = wanted?;
        assert_eq!(format!("{wanted:?}"), "WriteDown(Pcm(19200000 bytes))");
        assert_eq!(wanted, Dictation::WriteDown(Pcm(sound)));
        let response = response?;
        assert!(
            response.ends_with(r#"{"text":"Größer bitte"}"#),
            "{response}"
        );
        Ok(())
    })
}

#[test]
fn a_longer_recording_may_take_longer() {
    let minutes = |minutes: usize| Dictation::WriteDown(Pcm(vec![0; minutes * 60 * 32_000]));
    for (what, longest) in [
        (Dictation::Prepare, 10),
        (minutes(1), 10),
        (minutes(5), 10),
        (minutes(10), 20),
    ] {
        assert_eq!(
            answer_timeout(&what),
            Duration::from_mins(longest),
            "{what:?}"
        );
    }
}

#[test]
fn what_is_missing_is_explained() -> TestResult {
    serve(false, None, async |addr, bridge| {
        let (_, token) = pair_device(addr, &bridge, "").await?;
        for (error, status, code, says) in [
            (DictationError::NotOpen, 409, "not_open", "closed"),
            (DictationError::NoModel, 409, "no_model", "Whisper models"),
            (DictationError::Downloading, 409, "downloading", "still"),
            (DictationError::Failed("Boom".into()), 503, "failed", "Boom"),
        ] {
            let (response, answered) = tokio::join!(dictate(addr, &token, &[0, 0]), async {
                asked(&bridge).await?.1.respond(Err(error));
                TestResult::Ok(())
            });
            answered?;
            let response = response?;
            assert!(
                response.starts_with(&format!("HTTP/1.1 {status}")),
                "{response}"
            );
            assert!(
                response.contains(&format!(r#""code":"{code}""#)),
                "{response}"
            );
            assert!(response.contains(says), "{response}");
        }
        // The editor closes without an answer.
        let (response, gone) = tokio::join!(dictate(addr, &token, &[0, 0]), async {
            drop(asked(&bridge).await?);
            TestResult::Ok(())
        });
        gone?;
        assert!(response?.contains("not_open"));
        Ok(())
    })
}

#[test]
fn only_a_recording_of_a_paired_phone_reaches_the_desktop() -> TestResult {
    serve(false, None, async |addr, bridge| {
        let (_, token) = pair_device(addr, &bridge, "").await?;
        for (token, sound, status) in [
            ("wrong", vec![0, 0], "401"),
            (&*token, Vec::new(), "400"),
            (&*token, vec![0; 3], "400"),
            (&*token, vec![0; DICTATION_BODY_LIMIT + 2], "413"),
        ] {
            let response = dictate(addr, token, &sound).await?;
            assert!(
                response.starts_with(&format!("HTTP/1.1 {status}")) || response.is_empty(),
                "{status}: {response}"
            );
        }
        let prepare = request("POST", "/api/v1/dictation/prepare", None, None);
        assert!(
            http_request(addr, &prepare)
                .await?
                .starts_with("HTTP/1.1 401")
        );
        assert!(bridge.command_receiver().is_empty());
        Ok(())
    })
}
