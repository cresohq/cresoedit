//! Talks over one open connection, the same way on both sides.

use std::future::Future;
use std::pin::pin;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt as _, BufReader};
use tokio::time::timeout;

use crate::greeting::Greeting;
use crate::outbox::{Next, Outbox};
use crate::wire::{self, Bye, Frame, WireError};

/// How long the other side may take for its greeting.
pub(crate) const GREETING_LIMIT: Duration = Duration::from_secs(10);
/// How long the last messages of a connection may take.
pub(crate) const FAREWELL_LIMIT: Duration = Duration::from_secs(1);

/// What one side does with what it hears.
pub(crate) trait Listener: Sync {
    fn heard(&self, frame: Frame) -> impl Future<Output = Result<(), WireError>> + Send;
    /// Everything was sent after a message had been refused.
    fn room(&self) -> impl Future<Output = ()> + Send;
}

/// Why a connection ended.
#[derive(Debug)]
pub(crate) enum Stop {
    /// The other side is gone.
    Closed,
    /// The other side ended it and said why.
    Bye(Bye),
    /// The other side was not understood, or the connection failed.
    Broken(WireError),
    /// This side ended it.
    Ended,
}

pub(crate) async fn write<S: AsyncWrite + Unpin>(
    stream: &mut S,
    frame: &Frame,
) -> Result<(), WireError> {
    stream.write_all(&wire::encode(frame)?).await?;
    Ok(())
}

/// Exchanges the first message in each direction.
pub(crate) async fn greet<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    own: &Greeting,
) -> Result<Greeting, WireError> {
    write(stream, &Frame::Hello(own.clone())).await?;
    match wire::read(stream).await? {
        Some(Frame::Hello(greeting)) => Ok(greeting),
        Some(_) => Err(WireError::Unexpected("the greeting is missing")),
        None => Err(WireError::CutOff),
    }
}

/// Sends what is in `outbox` and passes on what arrives, until either side ends the connection.
pub(crate) async fn run<S>(stream: S, outbox: &Outbox, listener: &impl Listener) -> Stop
where
    S: AsyncRead + AsyncWrite + Send,
{
    let (reader, writer) = tokio::io::split(stream);
    let mut reading = pin!(read_all(reader, listener));
    let mut writing = pin!(write_all(writer, outbox, listener));
    let mut written = false;
    let stop = tokio::select! {
        stop = &mut reading => stop,
        result = &mut writing => {
            written = true;
            match result {
                Ok(()) => Stop::Ended,
                // The other side is gone, but may have said why before.
                Err(err) => timeout(FAREWELL_LIMIT, reading)
                    .await
                    .unwrap_or(Stop::Broken(err)),
            }
        }
        () = outbox.ended() => Stop::Ended,
    };
    let understood = !matches!(&stop, Stop::Broken(err)
        if !matches!(err, WireError::Io(_) | WireError::CutOff));
    if !understood {
        outbox.end(Some(Bye::InvalidMessage));
    }
    if !written && (!understood || matches!(stop, Stop::Ended)) {
        // A side that does not read anymore must not keep the connection open. How far this came
        // makes no difference.
        let _ = timeout(FAREWELL_LIMIT, writing).await;
    }
    // Refuses everything that is sent from now on.
    outbox.end(None);
    stop
}

async fn read_all<R: AsyncRead + Unpin>(reader: R, listener: &impl Listener) -> Stop {
    let mut reader = BufReader::new(reader);
    loop {
        let heard = match wire::read(&mut reader).await {
            Ok(None) => return Stop::Closed,
            Ok(Some(Frame::Bye { reason })) => return Stop::Bye(reason),
            Ok(Some(frame)) => listener.heard(frame).await,
            Err(err) => Err(err),
        };
        if let Err(err) = heard {
            return Stop::Broken(err);
        }
    }
}

async fn write_all<W: AsyncWrite + Unpin>(
    mut writer: W,
    outbox: &Outbox,
    listener: &impl Listener,
) -> Result<(), WireError> {
    loop {
        match outbox.next().await {
            // No flush: on Windows it would wait until the other side has read everything.
            Next::Write(bytes) => writer.write_all(&bytes).await?,
            Next::Room => listener.room().await,
            Next::End => return Ok(()),
        }
    }
}
