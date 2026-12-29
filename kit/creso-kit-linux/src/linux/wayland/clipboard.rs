// Modified for creso-kit; see kit/ORIGIN.md.
use std::{
    fs::File,
    io::{ErrorKind, Write},
    os::fd::{AsRawFd, BorrowedFd, OwnedFd},
    rc::Rc,
};

use calloop::{LoopHandle, PostAction};
use filedescriptor::Pipe;
use strum::IntoEnumIterator;
use wayland_client::{Connection, protocol::wl_data_offer::WlDataOffer};

use crate::linux::platform::{PIPE_READ_TIMEOUT, read_fd_with_timeout};
use gpui::{ClipboardEntry, ClipboardItem, Image, ImageFormat, hash};
use gpui_util::ResultExt as _;

/// Text mime types that we'll offer to other programs.
pub(crate) const TEXT_MIME_TYPES: [&str; 3] =
    ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
pub(crate) const FILE_LIST_MIME_TYPE: &str = "text/uri-list";

/// Text mime types that we'll accept from other programs.
pub(crate) const ALLOWED_TEXT_MIME_TYPES: [&str; 2] = ["text/plain;charset=utf-8", "UTF8_STRING"];

pub(crate) struct Clipboard {
    connection: Connection,
    loop_handle: LoopHandle<'static, ()>,
    self_mime: String,

    // Internal clipboard
    contents: Option<ClipboardItem>,

    // External clipboard
    cached_read: Option<ClipboardItem>,
    current_offer: Option<DataOffer<WlDataOffer>>,
}

pub(crate) trait ReceiveData {
    fn receive_data(&self, mime_type: String, fd: BorrowedFd<'_>);
}

impl ReceiveData for WlDataOffer {
    fn receive_data(&self, mime_type: String, fd: BorrowedFd<'_>) {
        self.receive(mime_type, fd);
    }
}

#[derive(Clone, Debug)]
/// Wrapper for `WlDataOffer`, used to help track mime types.
pub(crate) struct DataOffer<T: ReceiveData> {
    pub(super) inner: T,
    mime_types: Vec<String>,
}

impl<T: ReceiveData> DataOffer<T> {
    pub(super) fn new(offer: T) -> Self {
        Self {
            inner: offer,
            mime_types: Vec::new(),
        }
    }

    pub(super) fn add_mime_type(&mut self, mime_type: String) {
        self.mime_types.push(mime_type)
    }

    fn has_mime_type(&self, mime_type: &str) -> bool {
        self.mime_types.iter().any(|t| t == mime_type)
    }

    fn read_bytes(&self, connection: &Connection, mime_type: &str) -> Option<Vec<u8>> {
        let pipe = Pipe::new().log_err()?;
        self.inner.receive_data(mime_type.to_string(), unsafe {
            BorrowedFd::borrow_raw(pipe.write.as_raw_fd())
        });
        let fd = pipe.read;
        drop(pipe.write);

        connection.flush().log_err()?;

        match read_fd_with_timeout(fd, PIPE_READ_TIMEOUT) {
            Ok(bytes) => Some(bytes),
            Err(err) => {
                log::error!("error reading clipboard pipe: {err:?}");
                None
            }
        }
    }

    fn read_text(&self, connection: &Connection) -> Option<ClipboardItem> {
        let mime_type = self.mime_types.iter().find(|&mime_type| {
            ALLOWED_TEXT_MIME_TYPES
                .iter()
                .any(|&allowed| allowed == mime_type)
        })?;
        let bytes = self.read_bytes(connection, mime_type)?;
        let text_content = match String::from_utf8(bytes) {
            Ok(content) => content,
            Err(e) => {
                log::error!("Failed to convert clipboard content to UTF-8: {}", e);
                return None;
            }
        };

        // Normalize the text to unix line endings, otherwise
        // copying from eg: firefox inserts a lot of blank
        // lines, and that is super annoying.
        let result = text_content.replace("\r\n", "\n");
        Some(ClipboardItem::new_string(result))
    }

    // Files copied in a file manager.
    fn read_file_list(&self, connection: &Connection) -> Option<gpui::ExternalPaths> {
        let mime_type = crate::linux::file_list::MIME_TYPES
            .into_iter()
            .find(|mime_type| self.has_mime_type(mime_type))?;
        crate::linux::file_list::parse(&self.read_bytes(connection, mime_type)?)
    }

    fn read_image(&self, connection: &Connection) -> Option<ClipboardItem> {
        for format in ImageFormat::iter() {
            let mime_type = format.mime_type();
            if !self.has_mime_type(mime_type) {
                continue;
            }

            if let Some(bytes) = self.read_bytes(connection, mime_type) {
                let id = hash(&bytes);
                return Some(ClipboardItem {
                    entries: vec![ClipboardEntry::Image(Image { format, bytes, id })],
                });
            }
        }
        None
    }
}

impl Clipboard {
    pub(super) fn new(connection: Connection, loop_handle: LoopHandle<'static, ()>) -> Self {
        Self {
            connection,
            loop_handle,
            self_mime: format!("pid/{}", std::process::id()),

            contents: None,

            cached_read: None,
            current_offer: None,
        }
    }

    pub(super) fn set(&mut self, item: ClipboardItem) {
        self.contents = Some(item);
    }

    pub(super) fn set_offer(&mut self, data_offer: Option<DataOffer<WlDataOffer>>) {
        self.cached_read = None;
        self.current_offer = data_offer;
    }

    pub(super) fn self_mime(&self) -> String {
        self.self_mime.clone()
    }

    pub(super) fn send(&self, mime_type: String, fd: OwnedFd) {
        // Copied files in the file list formats, see `write_to_clipboard`.
        if let Some(files) = self
            .contents
            .as_ref()
            .and_then(|contents| crate::linux::file_list::encode(contents, &mime_type))
        {
            self.send_bytes(fd, files);
            return;
        }
        if let Some(text) = self.contents.as_ref().and_then(|contents| contents.text()) {
            self.send_bytes(fd, text.as_bytes().to_owned());
        }
    }

    pub(super) fn read(&mut self) -> Option<ClipboardItem> {
        let offer = self.current_offer.as_ref()?;
        if let Some(cached) = self.cached_read.clone() {
            return Some(cached);
        }

        if offer.has_mime_type(&self.self_mime) {
            return self.contents.clone();
        }

        // Copied files are added as `ExternalPaths` after the text or image.
        let files = offer.read_file_list(&self.connection);
        let item = offer
            .read_text(&self.connection)
            .or_else(|| offer.read_image(&self.connection));
        let item = crate::linux::file_list::with_files(item, files)?;

        self.cached_read = Some(item.clone());
        Some(item)
    }

    pub(super) fn send_bytes(&self, fd: OwnedFd, bytes: Vec<u8>) {
        // The other program chose the pipe. If it blocked, a slow reader would stop the windows.
        let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
        let nonblocking =
            unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) };
        if flags < 0 || nonblocking < 0 {
            let error = std::io::Error::last_os_error();
            log::error!("could not send the clipboard: {error}");
            return;
        }
        let bytes = Rc::new(bytes);
        let mut written = 0;
        let sent = self.loop_handle.insert_source(
            calloop::generic::Generic::new(
                File::from(fd),
                calloop::Interest::WRITE,
                calloop::Mode::Level,
            ),
            {
                let bytes = Rc::clone(&bytes);
                move |_, file, _| {
                    let file = unsafe { file.get_mut() };
                    loop {
                        match file.write(&bytes[written..]) {
                            Ok(n) if written + n == bytes.len() => {
                                written += n;
                                break Ok(PostAction::Remove);
                            }
                            Ok(n) => written += n,
                            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                                break Ok(PostAction::Continue);
                            }
                            Err(_) => break Ok(PostAction::Remove),
                        }
                    }
                }
            },
        );
        if let Err(refused) = sent {
            // The loop cannot wait for a regular file, which never blocks either.
            let mut file = refused.inserted.unwrap();
            if !file.metadata().is_ok_and(|metadata| metadata.is_file()) {
                log::error!("could not send the clipboard: {}", refused.error);
            } else if let Err(error) = file.write_all(&bytes) {
                log::error!("could not send the clipboard: {error}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::io::{Read as _, Seek as _};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    use super::*;

    /// A clipboard whose connection nobody answers, and the other end of it.
    fn clipboard() -> anyhow::Result<(calloop::EventLoop<'static, ()>, Clipboard, UnixStream)> {
        let (ours, compositor) = UnixStream::pair()?;
        let event_loop = calloop::EventLoop::try_new()?;
        let clipboard = Clipboard::new(Connection::from_socket(ours)?, event_loop.handle());
        Ok((event_loop, clipboard, compositor))
    }

    #[test]
    fn a_program_may_take_the_clipboard_into_a_file() -> anyhow::Result<()> {
        let (_event_loop, clipboard, _compositor) = clipboard()?;
        let path = std::env::temp_dir().join(format!("clipboard-{}", std::process::id()));
        let mut file = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)?;
        std::fs::remove_file(&path)?;
        clipboard.send_bytes(file.try_clone()?.into(), b"copied".to_vec());
        file.rewind()?;
        let mut taken = String::new();
        file.read_to_string(&mut taken)?;
        assert_eq!(taken, "copied");
        Ok(())
    }

    #[test]
    fn a_program_that_stops_reading_the_clipboard_is_forgotten() -> anyhow::Result<()> {
        let (mut event_loop, clipboard, _compositor) = clipboard()?;
        let (reader, writer) = UnixStream::pair()?;
        clipboard.send_bytes(writer.into(), vec![0; 10_000_000]);
        event_loop.dispatch(Some(Duration::ZERO), &mut ())?;
        drop(reader);
        event_loop.dispatch(Some(Duration::ZERO), &mut ())?;
        Ok(())
    }

    #[derive(Default)]
    struct Offer(Cell<bool>);

    impl ReceiveData for Offer {
        fn receive_data(&self, _: String, fd: BorrowedFd<'_>) {
            let garbage = [0xff, 0xfe, 0x00, 0xd8];
            let written = fd
                .try_clone_to_owned()
                .and_then(|fd| File::from(fd).write_all(&garbage));
            self.0.set(written.is_ok());
        }
    }

    #[test]
    fn garbage_in_the_clipboard_is_no_text_and_does_no_harm_as_an_image() -> anyhow::Result<()> {
        let (_event_loop, clipboard, _compositor) = clipboard()?;
        for (mime_type, pasted) in [(TEXT_MIME_TYPES[0], false), ("image/png", true)] {
            let mut offer = DataOffer::new(Offer::default());
            offer.add_mime_type(mime_type.to_owned());
            let text = offer.read_text(&clipboard.connection);
            let image = offer.read_image(&clipboard.connection);
            assert!(offer.inner.0.get(), "{mime_type} was not asked for");
            assert!(text.is_none(), "{mime_type}");
            assert_eq!(image.is_some(), pasted, "{mime_type}");
        }
        Ok(())
    }
}
