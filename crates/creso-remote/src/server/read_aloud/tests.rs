//! Reading a reply aloud against a running server; the test plays the desktop.

use std::collections::BTreeMap;
use std::net::SocketAddr;

use futures_util::StreamExt;
use tokio_tungstenite::tungstenite::Message;

use crate::RemoteBridge;
use crate::protocol::RemoteCommand;
use crate::read_aloud::{
    ReadAloudAt, ReadAloudCaller, ReadAloudEnded, ReadAloudFrame, ReadAloudReason,
};
use crate::server::chat_detail::tests::archive_snapshot;
use crate::server::tests::api_fixtures::desk;
use crate::server::tests::pair_device;
use crate::server::ws_tests::{
    Socket, TestResult, WAIT, close_code, connect_to, device_id_of, with_server,
};
use crate::ws::CLOSE_CODE_REVOKED;

type Failure = Box<dyn std::error::Error>;

const REPLY: &str = "ws-1/chats/chat-1/messages/2";

async fn listen(addr: SocketAddr, token: &str, message: &str) -> Result<Socket, Failure> {
    let url = format!("ws://{addr}/api/v1/workspaces/{message}/read-aloud");
    Ok(connect_to(&url, addr, token, None).await?)
}

async fn next(socket: &mut Socket) -> Result<Message, Failure> {
    loop {
        let message = tokio::time::timeout(WAIT, socket.next()).await?;
        match message.ok_or("the connection ended")?? {
            Message::Ping(_) | Message::Pong(_) => {}
            message => return Ok(message),
        }
    }
}

async fn caller(bridge: &RemoteBridge) -> Result<ReadAloudCaller, Failure> {
    match tokio::time::timeout(WAIT, bridge.command_receiver().recv()).await?? {
        RemoteCommand::ReadAloud(caller) => Ok(caller),
        command => Err(format!("expected a reply to read, got {command:?}").into()),
    }
}

#[test]
fn the_phone_gets_the_sound_of_a_reply() -> TestResult {
    with_server(None, |addr, bridge| async move {
        let _archive = desk::seed(&bridge)?;
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let mut socket = listen(addr, &token, REPLY).await?;
        let caller = caller(&bridge).await?;
        assert_eq!(caller.text, "Here is");
        assert_eq!(caller.from, 0);

        // Older apps without `from` do not receive position frames.
        caller
            .outgoing
            .send(ReadAloudFrame::At(ReadAloudAt {
                at: 0,
                weights: vec![12],
                tempo: None,
            }))
            .await?;
        let sound = ReadAloudFrame::Sound(vec![1, 2]);
        caller.outgoing.send(sound).await?;
        assert_eq!(next(&mut socket).await?, Message::Binary(vec![1, 2].into()));
        let end = ReadAloudEnded {
            reason: ReadAloudReason::Done,
            message: None,
        };
        caller.outgoing.send(ReadAloudFrame::Ended(end)).await?;
        let text = r#"{"reason":"done"}"#;
        assert_eq!(next(&mut socket).await?, Message::Text(text.into()));
        Ok(())
    })
}

#[test]
fn a_phone_can_ask_for_the_answer_alone() -> TestResult {
    with_server(None, |addr, bridge| async move {
        let archive = desk::seed(&bridge)?;
        let mut chat = desk::chat(desk::done())?;
        let reply = chat.messages.get_mut(1).ok_or("no reply")?;
        let reply = std::sync::Arc::make_mut(reply);
        "I look first.\n\nIt is ready.".clone_into(&mut reply.text);
        reply.answer_start = Some(15);
        bridge.sync_workspaces(desk::workspaces(chat, "main", archive.path())?);
        let (_, token) = pair_device(addr, &bridge, "").await?;
        for (part, wanted) in [
            ("?answer=1", "It is ready."),
            ("", "I look first.\n\nIt is ready."),
        ] {
            let url = format!("ws://{addr}/api/v1/workspaces/{REPLY}/read-aloud{part}");
            let _socket = connect_to(&url, addr, &token, None).await?;
            assert_eq!(caller(&bridge).await?.text, wanted);
        }
        Ok(())
    })
}

#[test]
fn an_archived_reply_can_be_read() -> TestResult {
    with_server(None, |addr, bridge| async move {
        bridge.set_read_aloud_enabled(true);
        let folder = tempfile::tempdir()?;
        let archive = BTreeMap::from([(String::from("ws"), archive_snapshot(folder.path())?)]);
        bridge.sync_workspaces(archive);
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let _socket = listen(addr, &token, "ws/chats/archived-1/messages/2").await?;
        assert_eq!(caller(&bridge).await?.text, "An old answer");
        Ok(())
    })
}

#[test]
fn the_desktop_notices_when_the_phone_stops() -> TestResult {
    with_server(None, |addr, bridge| async move {
        let _archive = desk::seed(&bridge)?;
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let socket = listen(addr, &token, REPLY).await?;
        let caller = caller(&bridge).await?;
        assert!(!caller.outgoing.is_closed());
        drop(socket);
        tokio::time::timeout(WAIT, async {
            while !caller.outgoing.is_closed() {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await?;
        Ok(())
    })
}

#[test]
fn what_cannot_be_read_is_explained() -> TestResult {
    with_server(None, |addr, bridge| async move {
        let _archive = desk::seed(&bridge)?;
        let (_, token) = pair_device(addr, &bridge, "").await?;
        // The user's own prompt, and a message that does not exist.
        for message in ["ws-1/chats/chat-1/messages/1", "ws-1/chats/gone/messages/2"] {
            let mut socket = listen(addr, &token, message).await?;
            let text = next(&mut socket).await?.into_text()?;
            assert!(text.contains("not there any more"), "{text}");
        }
        bridge.set_read_aloud_enabled(false);
        let mut socket = listen(addr, &token, REPLY).await?;
        let text = next(&mut socket).await?.into_text()?;
        assert!(text.contains(r#""reason":"failed""#), "{text}");
        assert!(text.contains("Read replies aloud"), "{text}");
        assert!(bridge.command_receiver().is_empty());
        Ok(())
    })
}

#[test]
fn it_needs_a_paired_device_and_ends_with_its_pairing() -> TestResult {
    with_server(None, |addr, bridge| async move {
        let _archive = desk::seed(&bridge)?;
        assert!(listen(addr, "wrong", REPLY).await.is_err());
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let mut socket = listen(addr, &token, REPLY).await?;
        let _caller = caller(&bridge).await?;
        assert!(bridge.revoke_device(&device_id_of(&bridge, 0)?)?);
        assert_eq!(close_code(&mut socket).await?, CLOSE_CODE_REVOKED);
        Ok(())
    })
}

#[test]
fn a_phone_can_resume_from_a_sentence_and_receive_position_marks() -> TestResult {
    with_server(None, |addr, bridge| async move {
        let _archive = desk::seed(&bridge)?;
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let url = format!("ws://{addr}/api/v1/workspaces/{REPLY}/read-aloud?from=3");
        let mut socket = connect_to(&url, addr, &token, None).await?;
        let caller = caller(&bridge).await?;
        assert_eq!(caller.from, 3);
        caller
            .outgoing
            .send(ReadAloudFrame::At(ReadAloudAt {
                at: 3,
                weights: vec![40, 25],
                tempo: Some(75),
            }))
            .await?;
        assert_eq!(
            next(&mut socket).await?,
            Message::Text(r#"{"at":3,"weights":[40,25],"tempo":75}"#.into())
        );
        Ok(())
    })
}
