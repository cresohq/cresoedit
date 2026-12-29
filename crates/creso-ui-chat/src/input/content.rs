//! Files of this computer for a chat of another one, which cannot read them: what is in them is
//! attached.

use std::ffi::OsStr;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use creso_agents::{AttachedImage, ContextAttachment, MAX_CLIPBOARD_IMAGE_BYTES};
use creso_chats_client::copy::ChatKey;
use creso_chats_client::protocol::ChatAction;
use creso_kit::Window;
use creso_ui_agents::chats;

use super::next_paste;
use crate::text_handoff::named_text_attachment;
use crate::{Chat, ChatContext};

/// The longest text that is attached.
const MAX_TEXT_BYTES: usize = 1024 * 1024;
const IMAGE_TYPES: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];

/// What is in a file.
#[derive(Debug, PartialEq)]
enum Content {
    Image(Box<AttachedImage>),
    Text(Box<ContextAttachment>),
}

/// Why a file cannot be attached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refused {
    Folder,
    TooBig,
    /// It is neither an image nor text.
    Unknown,
    Empty,
    Unreadable,
}

impl Refused {
    fn text(self, name: &str) -> String {
        match self {
            Self::Folder => tr!("computers.window.attach_folder", name),
            Self::TooBig => tr!("computers.window.attach_too_big", name),
            Self::Unknown => tr!("computers.window.attach_unknown", name),
            Self::Empty => tr!("computers.window.attach_empty", name),
            Self::Unreadable => tr!("computers.window.attach_unreadable", name),
        }
    }
}

fn is_image(path: &Path) -> bool {
    let extension = path.extension().and_then(OsStr::to_str);
    extension.is_some_and(|extension| {
        let mut types = IMAGE_TYPES.iter();
        types.any(|known| known.eq_ignore_ascii_case(extension))
    })
}

#[expect(
    clippy::disallowed_methods,
    reason = "only called on the background executor"
)]
fn read(path: &Path) -> Result<Content, Refused> {
    let unreadable = |error: io::Error| {
        tracing::warn!(%error, "Could not read a file to attach it");
        Refused::Unreadable
    };
    let metadata = std::fs::metadata(path).map_err(unreadable)?;
    if metadata.is_dir() {
        return Err(Refused::Folder);
    }
    if !metadata.is_file() {
        return Err(Refused::Unknown);
    }
    let is_image = is_image(path);
    let limit = if is_image {
        MAX_CLIPBOARD_IMAGE_BYTES
    } else {
        MAX_TEXT_BYTES
    };
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).map_err(unreadable)?;
    // The file may grow meanwhile.
    let one_more = u64::try_from(limit).unwrap_or(u64::MAX).saturating_add(1);
    let read = file.take(one_more).read_to_end(&mut bytes);
    if read.map_err(unreadable)? > limit {
        return Err(Refused::TooBig);
    }
    if is_image {
        let image = AttachedImage::from_bytes(&bytes).map_err(|_| Refused::Unknown)?;
        return Ok(Content::Image(Box::new(image)));
    }
    let text = String::from_utf8(bytes).map_err(|_| Refused::Unknown)?;
    if text.contains('\0') {
        return Err(Refused::Unknown);
    }
    let name = creso_core::text::file_label(path);
    let mut chip = named_text_attachment(&name, &text).ok_or(Refused::Empty)?;
    chip.path = PathBuf::from("clipboard").join(name);
    Ok(Content::Text(Box::new(chip)))
}

impl Chat {
    /// Reads `paths` and attaches what is in them to the shown chat.
    pub(super) fn attach_contents(
        chat_key: ChatKey,
        paths: Vec<PathBuf>,
        window: &Window,
        cx: &ChatContext<'_>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            for path in paths {
                let name = creso_core::text::file_label(&path);
                let content = cx.background_executor().spawn(async move { read(&path) });
                let content = content.await;
                let attached = this.update_in(cx, |chat, window, cx| {
                    match content {
                        Ok(Content::Text(chip)) => {
                            // Another chat may be shown by now, and the text belongs to this one.
                            if chat.active_agent_session_id(cx) == Some(chat_key) {
                                chat.insert_inline_attachment(*chip, window, cx);
                            }
                        }
                        Ok(Content::Image(image)) => chat.attach_image(chat_key, *image, cx),
                        Err(refused) => chat.set_error(refused.text(&name)),
                    }
                    cx.notify();
                });
                if attached.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn attach_image(&mut self, chat: ChatKey, image: AttachedImage, cx: &mut ChatContext<'_>) {
        let session = self.agent_session(chat, cx);
        if session.is_some_and(|chat| chat.supports_images == Some(false)) {
            self.set_error(tr!("agents.shared.this_agent_does_not_accept_image"));
            return;
        }
        let paste = next_paste();
        cx.act_or_say(chat, ChatAction::BeginPaste { paste });
        let image = Some(image);
        chats::act(chat, ChatAction::FinishPaste { paste, image }, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{Content, MAX_TEXT_BYTES, Refused, read};

    #[test]
    fn only_texts_and_images_are_attached() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let file = |name: &str, content: &[u8]| {
            let path = folder.path().join(name);
            std::fs::write(&path, content).map(|()| path)
        };
        let Ok(Content::Text(chip)) = read(&file("notes.md", "one\nzwö".as_bytes())?) else {
            return Err("a text was refused".into());
        };
        assert_eq!(chip.snippet.as_deref(), Some("one\nzwö"));
        // The agent there must not take it for a file it can read.
        assert_eq!(chip.path, std::path::Path::new("clipboard/notes.md"));
        let long = vec![b'a'; MAX_TEXT_BYTES + 1];
        let refused = [
            (read(folder.path()), Refused::Folder),
            (read(&file("long.txt", &long)?), Refused::TooBig),
            (read(&file("program", b"\x7fELF\0\0")?), Refused::Unknown),
            (read(&file("broken.png", b"no image")?), Refused::Unknown),
            (read(&file("empty.txt", b"")?), Refused::Empty),
            (read(&folder.path().join("gone")), Refused::Unreadable),
        ];
        for (read, expected) in refused {
            assert_eq!(read, Err(expected));
        }
        Ok(())
    }
}
