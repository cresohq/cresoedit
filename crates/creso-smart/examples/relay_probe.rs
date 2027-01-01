//! Tries a relay with two real clients: the handshake, encrypted data both ways, and connecting again.
//!
//! ```text
//! cargo run -p creso-smart --example relay_probe -- id <key file>
//! cargo run -p creso-smart --example relay_probe -- test <key file> <relay address>
//! ```
//!
//! `id` prints the public ID that the relay must allow, and creates the key. `test` uses the relay only: with UDP
//! turned off there is no other way, and every step checks that.

use std::error::Error;
use std::io::Write as _;
use std::path::Path as FilePath;
use std::time::{Duration, Instant};

use creso_smart::{Host, HostOptions, Line, LineError, Path, Reach, RelayAddress, SecretKey};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

type Done<T> = Result<T, Box<dyn Error>>;

const BYTES: usize = 2 * 1024 * 1024;

fn main() -> Done<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let arguments: Vec<_> = arguments.iter().map(String::as_str).collect();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    match *arguments {
        ["id", file] => say(&key(file.as_ref())?.public().to_string()),
        ["test", file, relay] => {
            let relay = RelayAddress::read(relay)?;
            runtime.block_on(test(key(file.as_ref())?, relay))
        }
        _ => Err("relay_probe id <key file> | test <key file> <relay address>".into()),
    }
}

fn say(text: &str) -> Done<()> {
    Ok(writeln!(std::io::stdout(), "{text}")?)
}

fn key(file: &FilePath) -> Done<SecretKey> {
    if let Ok(bytes) = std::fs::read(file) {
        let bytes: [u8; 32] = bytes.as_slice().try_into()?;
        return Ok(SecretKey::from_bytes(&bytes));
    }
    let key = SecretKey::generate();
    std::fs::write(file, key.to_bytes())?;
    Ok(key)
}

async fn test(secret: SecretKey, relay: RelayAddress) -> Done<()> {
    let (host, mut arrived) = Host::start(
        HostOptions {
            secret,
            relay: relay.clone(),
        },
        |_| creso_smart::Admit::Invited,
    )
    .await?;
    tokio::spawn(async move {
        while let Some(mut arrived) = arrived.recv().await {
            tokio::spawn(async move {
                let (mut from, mut to) = tokio::io::split(&mut arrived.stream);
                let _ = tokio::io::copy(&mut from, &mut to).await;
                let _ = to.shutdown().await;
            });
        }
    });
    let invitation = host.invitation("TEST", Duration::from_mins(2));
    let mut reach = Reach::invited(&invitation)?;
    reach.only_relay = true;
    let started = Instant::now();
    let line = reached(&reach).await?;
    say(&format!(
        "first contact with an invitation: {:?}",
        started.elapsed()
    ))?;
    exchange(&line, &relay).await?;
    line.close().await;

    // A paired device has a ticket for its own ID.
    reach.ticket = host.ticket_for(reach.secret.public());
    let started = Instant::now();
    let line = reached(&reach).await?;
    say(&format!(
        "connected again as a paired device: {:?}",
        started.elapsed()
    ))?;
    exchange(&line, &relay).await?;
    line.close().await;

    let other = Reach {
        secret: SecretKey::generate(),
        ..reach.clone()
    };
    refused("the ticket of another device", &other).await?;
    let stranger = SecretKey::generate();
    let forged = creso_smart::Ticket::sign(&stranger, None, u32::MAX);
    refused(
        "a ticket of an unknown computer",
        &Reach {
            ticket: forged,
            ..reach
        },
    )
    .await?;
    host.end().await;
    say("all steps passed, and only through the relay")
}

/// The computer needs a moment until the relay knows it.
async fn reached(reach: &Reach) -> Done<Line> {
    for _ in 0..3 {
        match Line::open(reach).await {
            Ok(line) => return Ok(line),
            Err(error) => say(&format!("not yet: {error}"))?,
        }
    }
    Err("the relay does not connect the two".into())
}

async fn exchange(line: &Line, relay: &RelayAddress) -> Done<()> {
    let on_relay = || *line.path().borrow() == Some(Path::Relay(relay.name()));
    if !on_relay() {
        return Err(format!("not through the relay: {:?}", line.path().borrow()).into());
    }
    let started = Instant::now();
    let (mut from, mut to) = tokio::io::split(line.stream().await?);
    let sent: Vec<u8> = (0_u32..).flat_map(u32::to_le_bytes).take(BYTES).collect();
    let mut got = Vec::new();
    let sending = async {
        to.write_all(&sent).await?;
        to.shutdown().await
    };
    let (written, read) = tokio::join!(sending, from.read_to_end(&mut got));
    written?;
    read?;
    if got != sent || !on_relay() {
        return Err("the data did not come back as it was, or took another way".into());
    }
    say(&format!(
        "{BYTES} bytes there and back: {:?}",
        started.elapsed()
    ))
}

async fn refused(what: &str, reach: &Reach) -> Done<()> {
    match Line::open(reach).await {
        Err(LineError::NoAnswer | LineError::Network(_)) => say(&format!("{what} was refused")),
        other => Err(format!("{what}: {other:?}").into()),
    }
}
