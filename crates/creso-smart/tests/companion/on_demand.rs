//! The connection of a phone, which is there only while somebody uses it.

use std::time::Duration;

use creso_smart::{Access, Event, Invitation, LineError, Newcomer, OnDemand, Path};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::NO_RELAY;
use crate::common::{Computer, TestResult};

const SOON: Duration = Duration::from_secs(60);

/// The next path. What else happened does not matter.
async fn path(events: &mut UnboundedReceiver<Event>) -> TestResult<Option<Path>> {
    loop {
        let event = tokio::time::timeout(SOON, events.recv()).await?;
        if let Event::Path(path) = event.ok_or("nothing comes any more")? {
            return Ok(path);
        }
    }
}

const PHONE: Newcomer<'_> = Newcomer {
    label: "Phone",
    client_id: None,
    kind: "phone",
};

#[test]
fn what_nobody_uses_can_be_ended_before_its_time() -> TestResult {
    let computer = Computer::new(NO_RELAY, None)?;
    let invitation = Invitation::read(&computer.invites()?)?;
    tokio::runtime::Runtime::new()?.block_on(async {
        let access = Access::pair(&invitation, PHONE).await?.access;
        // It would stay for an hour.
        let (way, mut events) = OnDemand::new(access, Duration::from_secs(3600));
        way.close_unused();
        let used = way.stream().await?;
        assert_eq!(path(&mut events).await?, Some(Path::Lan));
        way.close_unused();
        let second = way.stream().await?;
        drop((used, second));
        way.close_unused();
        // Nothing came before this, so the connection in use stayed.
        assert_eq!(path(&mut events).await?, None);
        let _again = way.stream().await?;
        assert_eq!(path(&mut events).await?, Some(Path::Lan));
        TestResult::Ok(())
    })
}

#[test]
fn it_is_there_while_somebody_uses_it() -> TestResult {
    let computer = Computer::new(NO_RELAY, None)?;
    let invitation = Invitation::read(&computer.invites()?)?;
    tokio::runtime::Runtime::new()?.block_on(async {
        let access = Access::pair(&invitation, PHONE).await?.access;
        let (way, mut events) = OnDemand::new(access.clone(), Duration::from_millis(50));
        let mut first = way.stream().await?;
        assert_eq!(path(&mut events).await?, Some(Path::Lan));
        let second = way.stream().await?;
        drop(second);
        // Far longer than it may be unused. Nothing ends it, because there is no event for that.
        let waits = tokio::time::timeout(Duration::from_millis(500), path(&mut events)).await;
        assert!(waits.is_err(), "{waits:?}");
        let asks = format!(
            "GET /api/v1/me HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer {}\r\nConnection: close\r\n\r\n",
            access.token
        );
        first.write_all(asks.as_bytes()).await?;
        let mut answer = String::new();
        first.read_to_string(&mut answer).await?;
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        drop(first);
        assert_eq!(path(&mut events).await?, None, "nobody uses it");

        // It comes back by itself, and goes at once when it must take another way.
        let _third = way.stream().await?;
        assert_eq!(path(&mut events).await?, Some(Path::Lan));
        way.use_only_relay(true).await;
        assert_eq!(path(&mut events).await?, None);
        assert!(way.access().only_relay);
        let forced = way.stream().await.map(|_| ());
        assert!(forced.is_err(), "there is no relay, and no other way may be taken");
        way.use_only_relay(false).await;
        let _fourth = way.stream().await?;

        let devices = computer.bridge.list_devices();
        let device = devices.first().ok_or("no device")?;
        assert!(computer.bridge.revoke_device(&device.id)?);
        while path(&mut events).await?.is_some() {}
        let removed = way.stream().await.map(|_| ());
        assert_eq!(removed, Err(LineError::NotPaired));
        TestResult::Ok(())
    })
}
