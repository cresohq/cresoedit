//! The connection of a Live call against a running server; the test plays the desktop.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

use crate::RemoteBridge;
use crate::live_call::{LiveCaller, LiveClientMessage, LiveFrame, LiveServerMessage, LiveState};
use crate::protocol::RemoteCommand;
use crate::server::tests::pair_device;
use crate::server::ws_tests::{Socket, TestResult, WAIT, close_code, connect_to, with_server};
use crate::ws::CLOSE_CODE_REVOKED;

type Failure = Box<dyn std::error::Error>;

async fn call(
    addr: std::net::SocketAddr,
    bridge: &RemoteBridge,
) -> Result<(Socket, LiveCaller), Failure> {
    let (_, token) = pair_device(addr, bridge, "").await?;
    let mut socket = connect_to(&format!("ws://{addr}/api/v1/live"), addr, &token, None).await?;
    let start = r#"{"type":"start","workspace_id":"ws-1","chat_id":"chat-1","language":"de-DE"}"#;
    socket.send(Message::Text(start.into())).await?;
    let command = tokio::time::timeout(WAIT, bridge.command_receiver().recv()).await??;
    let RemoteCommand::OpenLiveCall(caller) = command else {
        return Err(format!("expected a call, got {command:?}").into());
    };
    Ok((socket, caller))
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

#[test]
fn messages_and_sound_go_both_ways() -> TestResult {
    with_server(None, |addr, bridge| async move {
        let (mut socket, caller) = call(addr, &bridge).await?;
        assert_eq!(caller.start.chat(), Some(("ws-1", "chat-1")));
        assert_eq!(caller.start.language, "de-DE");
        assert_eq!(bridge.connected_clients(), 1);

        for text in [
            r#"{"type":"from_the_future"}"#,
            "no json",
            r#"{"type":"say","text":"Hallo"}"#,
        ] {
            socket.send(Message::Text(text.into())).await?;
        }
        assert_eq!(caller.incoming.recv().await?, LiveClientMessage::Unknown);
        let said = LiveClientMessage::Say {
            answers: None,
            text: String::from("Hallo"),
            recorded: false,
        };
        assert_eq!(caller.incoming.recv().await?, said);
        socket.send(Message::Binary(vec![7, 8].into())).await?;
        let sound = LiveClientMessage::Sound(vec![7, 8]);
        assert_eq!(caller.incoming.recv().await?, sound);

        let state = LiveServerMessage::State {
            turn: 1,
            state: LiveState::Listening,
            working: true,
        };
        caller.outgoing.send(LiveFrame::Message(state)).await?;
        caller
            .outgoing
            .send(LiveFrame::Sound {
                turn: 1,
                pcm: vec![5, 6],
            })
            .await?;
        let text = r#"{"type":"state","turn":1,"state":"listening","working":true}"#;
        assert_eq!(next(&mut socket).await?, Message::Text(text.into()));
        assert_eq!(
            next(&mut socket).await?,
            Message::Binary(vec![1, 0, 0, 0, 5, 6].into())
        );

        drop(caller);
        assert!(matches!(
            next(&mut socket).await,
            Ok(Message::Close(_)) | Err(_)
        ));
        Ok(())
    })
}

#[test]
fn the_desktop_notices_when_the_phone_is_gone() -> TestResult {
    with_server(None, |addr, bridge| async move {
        let (socket, caller) = call(addr, &bridge).await?;
        drop(socket);
        let gone = tokio::time::timeout(WAIT, caller.incoming.recv()).await?;
        assert!(gone.is_err());
        Ok(())
    })
}

#[test]
fn a_call_needs_a_paired_device_and_ends_with_its_pairing() -> TestResult {
    with_server(None, |addr, bridge| async move {
        let url = format!("ws://{addr}/api/v1/live");
        assert!(connect_to(&url, addr, "wrong", None).await.is_err());
        let (mut socket, caller) = call(addr, &bridge).await?;
        bridge.revoke_device(&caller.device_id)?;
        assert_eq!(close_code(&mut socket).await?, CLOSE_CODE_REVOKED);
        let gone = tokio::time::timeout(Duration::from_secs(60), caller.incoming.recv()).await?;
        assert!(gone.is_err());
        Ok(())
    })
}
