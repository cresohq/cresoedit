//! A named pipe that only this user can open, under a random name in the user's profile.

use std::io;

use creso_core::windows_user::{current_user_sid, user_only_sddl};
use interprocess::ConnectWaitMode;
use interprocess::os::windows::named_pipe::PipeListenerOptions;
use interprocess::os::windows::named_pipe::pipe_mode::Bytes;
use interprocess::os::windows::named_pipe::tokio::{PipeListener, PipeStream};
use interprocess::os::windows::security_descriptor::SecurityDescriptor;
use widestring::U16CString;

use super::Found;
use crate::place::Place;

pub(crate) type Stream = PipeStream<Bytes, Bytes>;

/// Every pipe of a manager is a local pipe whose name starts like this. The process ID and
/// 128 random bits follow.
const PIPE_PREFIX: &str = r"\\.\pipe\creso-manager-";

#[derive(Debug)]
pub(crate) struct Endpoint {
    listener: PipeListener<Bytes, Bytes>,
}

impl Endpoint {
    /// Listens under a new name and leaves that name in `place`. Only the holder of the
    /// manager's lock may call it.
    pub(crate) fn open(place: &Place) -> io::Result<Self> {
        let mut nonce = [0_u8; 16];
        getrandom::fill(&mut nonce).map_err(|err| io::Error::other(err.to_string()))?;
        let nonce = u128::from_le_bytes(nonce);
        let name = format!("{PIPE_PREFIX}{}-{nonce:032x}", std::process::id());
        let sddl = U16CString::from_str(user_only_sddl(&current_user_sid()?))
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
        // Other computers are refused as well: `accept_remote` stays off.
        let mut options = PipeListenerOptions::new().path(name.as_str());
        options.security_descriptor = Some(SecurityDescriptor::deserialize(&sddl)?);
        // The first instance is created with FILE_FLAG_FIRST_PIPE_INSTANCE: a taken name fails.
        let listener = options.create_tokio_duplex::<Bytes>()?;
        creso_core::private_file::write(place.folder(), "manager.pipe", name.as_bytes())?;
        Ok(Self { listener })
    }

    pub(crate) async fn accept(&self) -> io::Result<Stream> {
        self.listener.accept().await
    }

    /// Stops listening. The name leads nowhere from now on.
    pub(crate) fn close(self) {
        drop(self);
    }
}

/// Connects to the pipe named in `place`. The name may be the one of a manager that crashed.
pub(crate) async fn connect(place: &Place) -> io::Result<Found> {
    let Some(name) = creso_core::private_file::read(&place.pipe_file())? else {
        return Ok(Found::Nobody);
    };
    let name = name.trim();
    let Some(manager) = manager_process(name) else {
        return Ok(Found::Nobody);
    };
    let wait = ConnectWaitMode::Timeout(std::time::Duration::from_millis(100));
    match Stream::connect_by_path_with_wait_mode(name, wait).await {
        // Another program may have taken the name after a crash.
        Ok(stream) if stream.server_process_id()? != manager => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the pipe of the chat manager belongs to another program",
        )),
        Ok(stream) => Ok(Found::Manager(stream)),
        Err(err) => match err.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => Ok(Found::Nobody),
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => Ok(Found::Busy),
            _ => Err(err),
        },
    }
}

/// The process ID in the name of a manager's pipe; `None` for every other name.
fn manager_process(name: &str) -> Option<u32> {
    let (process, nonce) = name.strip_prefix(PIPE_PREFIX)?.split_once('-')?;
    let random = nonce.len() == 32 && nonce.bytes().all(|byte| byte.is_ascii_hexdigit());
    random.then(|| process.parse().ok()).flatten()
}

/// Windows already refused everybody else when the pipe was opened: see [`user_only_sddl`] for
/// clients, and the process ID in the private name for the manager.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the Unix version asks the system, which can fail"
)]
pub(crate) const fn same_user(_stream: &Stream) -> io::Result<bool> {
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::manager_process;

    #[test]
    fn only_names_of_managers_are_used() {
        let nonce = "0123456789abcdef0123456789abcdef";
        let name = format!(r"\\.\pipe\creso-manager-42-{nonce}");
        assert_eq!(manager_process(&name), Some(42));
        for name in [
            format!(r"\\server\pipe\creso-manager-42-{nonce}"),
            format!(r"\\.\pipe\other-42-{nonce}"),
            format!(r"\\.\pipe\creso-manager-x-{nonce}"),
            format!(r"\\.\pipe\creso-manager-42-{nonce}\x"),
            String::from(r"\\.\pipe\creso-manager-42-"),
        ] {
            assert_eq!(manager_process(&name), None, "{name}");
        }
    }
}
