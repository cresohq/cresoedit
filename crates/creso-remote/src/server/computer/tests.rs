//! The connection of a computer against a running server; the test plays the chat logic.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Extension;
use futures_util::{SinkExt, StreamExt};
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Message;

use super::{Relayed, outlet};
use crate::RemoteBridge;
use crate::computer::{COMPUTER_ROUTE, ComputerCaller, MessageParts, message_parts};
use crate::protocol::RemoteCommand;
use crate::server::tests::pair_device;
use crate::server::ws_tests::{Socket, TestResult, WAIT, close_code, connect_to, with_server};
use crate::ws::CLOSE_CODE_REVOKED;

type Failure = Box<dyn std::error::Error>;

async fn call(
    addr: SocketAddr,
    bridge: &RemoteBridge,
) -> Result<(Socket, ComputerCaller), Failure> {
    let (_, token) = pair_device(addr, bridge, "").await?;
    let url = format!("ws://{addr}{COMPUTER_ROUTE}");
    let socket = connect_to(&url, addr, &token, None).await?;
    let command = tokio::time::timeout(WAIT, bridge.command_receiver().recv()).await??;
    let RemoteCommand::OpenComputer(caller) = command else {
        return Err(format!("expected a computer, got {command:?}").into());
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
fn long_messages_go_both_ways_and_the_end_is_heard() -> TestResult {
    with_server(None, |addr, bridge| async move {
        let (mut socket, caller) = call(addr, &bridge).await?;
        let long = "wörter ".repeat(40_000);
        for part in message_parts(&long) {
            socket.send(Message::Text(part.into())).await?;
        }
        assert_eq!(caller.incoming.recv().await?, long);

        caller.outgoing.send(long.clone()).await?;
        let mut parts = MessageParts::new(long.len());
        let heard = loop {
            let Message::Text(part) = next(&mut socket).await? else {
                return Err("expected text".into());
            };
            if let Some(message) = parts.take(part.as_str())? {
                break message;
            }
        };
        assert!(heard == long, "the same text comes out");

        // A mark of another version ends the connection instead of being skipped.
        socket.send(Message::Text("?".into())).await?;
        assert!(caller.incoming.recv().await.is_err());
        Ok(())
    })
}

#[test]
fn only_a_paired_computer_gets_in_and_revoking_it_ends_the_connection() -> TestResult {
    with_server(None, |addr, bridge| async move {
        let url = format!("ws://{addr}{COMPUTER_ROUTE}");
        for (token, origin) in [("wrong", None), ("wrong", Some("http://elsewhere"))] {
            assert!(connect_to(&url, addr, token, origin).await.is_err());
        }
        let (mut socket, caller) = call(addr, &bridge).await?;
        assert_eq!(
            (bridge.connected_computers(), bridge.connected_clients()),
            (1, 0)
        );
        bridge.revoke_device(&caller.device_id)?;
        assert_eq!(close_code(&mut socket).await?, CLOSE_CODE_REVOKED);
        assert!(caller.incoming.recv().await.is_err());
        Ok(())
    })
}

#[test]
fn through_a_relay_it_leaves_in_steps_and_the_end_waits_for_nothing() -> TestResult {
    let folder = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(folder.path().join("devices.json"), true);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let (_runs, shutdown) = tokio::sync::watch::channel(false);
        let router = crate::server::build_router(crate::server::AppRouterState {
            bridge: bridge.clone(),
            public_origin: None,
            shutdown,
        });
        let router = router.layer(Extension(Relayed(Arc::new(|| true))));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let service = router.into_make_service_with_connect_info::<SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, service).await });

        let start = Instant::now();
        let (mut socket, caller) = call(addr, &bridge).await?;
        // What was collected leaves with a ping. The next one is far away.
        let first = tokio::time::timeout(WAIT, socket.next()).await?;
        assert!(matches!(first, Some(Ok(Message::Ping(_)))), "{first:?}");
        for text in ["one", "two", "three"] {
            caller.outgoing.send(text.into()).await?;
        }
        assert_eq!(next(&mut socket).await?, Message::text(".one"));
        assert_eq!(next(&mut socket).await?, Message::text(".two"));
        assert!(start.elapsed() >= outlet::STEP, "it waits for what follows");
        assert_eq!(next(&mut socket).await?, Message::text(".three"));

        caller.outgoing.send("four".into()).await?;
        caller.outgoing.close();
        assert_eq!(next(&mut socket).await?, Message::text(".four"));
        assert!(matches!(next(&mut socket).await?, Message::Close(_)));
        Ok(())
    })
}
