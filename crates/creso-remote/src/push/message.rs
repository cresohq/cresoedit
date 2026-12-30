//! What a notification says, and its encryption for one phone.
//!
//! AES-256-GCM with the key of the phone: `nonce (12) | text | tag (16)` as unpadded base64url.
//! The text is JSON, filled up with spaces to a multiple of [`BLOCK`] bytes, so that its length
//! tells little about what it says.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use serde::Serialize;
use sha2::{Digest as _, Sha256};

use super::{PushKind, PushNotice};
use crate::RemoteError;

const BLOCK: usize = 256;
/// Apple and Google take 4 KiB, with what our push server adds.
const MOST_BYTES: usize = 2048;
/// Longest texts in bytes, before the JSON around them.
const MOST_TITLE: usize = 240;
const MOST_PROJECT: usize = 120;
const MOST_TEXT: usize = 900;
/// Names the format. The phone refuses anything else.
const PURPOSE: &[u8] = b"cresoedit push 1";

/// The key of one phone for one computer.
pub(crate) struct Key([u8; 32]);

impl Key {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        // Not base64 means not a key: the phone hears that it was refused.
        let bytes = URL_SAFE_NO_PAD.decode(text).ok()?;
        bytes.try_into().ok().map(Self)
    }
}

/// An encrypted notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sealed {
    /// A newer notification with the same one replaces this.
    pub(crate) tag: String,
    pub(crate) message: String,
}

#[derive(Serialize)]
struct Contents<'a> {
    v: u8,
    kind: PushKind,
    workspace_id: &'a str,
    chat_id: &'a str,
    /// The tag again, for the app: Google passes only the message on.
    tag: &'a str,
    title: &'a str,
    project: &'a str,
    text: &'a str,
}

/// The name under which newer notifications of a chat replace older ones. It says nothing about
/// the chat without the key. Every notification of Creso Pilot stays on its own.
pub(crate) fn tag(key: &Key, notice: &PushNotice) -> String {
    let own = if notice.kind == PushKind::Pilot {
        notice.message.as_str()
    } else {
        ""
    };
    let mut hash = Sha256::new();
    hash.update(key.0);
    for part in [&notice.workspace_id, &notice.chat_id, own] {
        hash.update([0]);
        hash.update(part);
    }
    let hash: [u8; 32] = hash.finalize().into();
    let half: Vec<u8> = hash.into_iter().take(16).collect();
    URL_SAFE_NO_PAD.encode(half)
}

pub(crate) fn seal(key: &Key, notice: &PushNotice) -> Result<Sealed, RemoteError> {
    let failed = |_| RemoteError::Push(String::from("could not encrypt"));
    let tag = tag(key, notice);
    let mut bytes = plain(notice, &tag)?;
    let mut nonce = [0; 12];
    getrandom::fill(&mut nonce).map_err(|err| RemoteError::Random(err.to_string()))?;
    let cipher = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &key.0).map_err(failed)?);
    cipher
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(PURPOSE),
            &mut bytes,
        )
        .map_err(failed)?;
    let mut sealed = nonce.to_vec();
    sealed.append(&mut bytes);
    Ok(Sealed {
        tag,
        message: URL_SAFE_NO_PAD.encode(sealed),
    })
}

/// The padded text.
fn plain(notice: &PushNotice, tag: &str) -> Result<Vec<u8>, RemoteError> {
    let title = shorten(&notice.title, MOST_TITLE);
    let project = shorten(&notice.workspace_name, MOST_PROJECT);
    let mut most_text = MOST_TEXT;
    loop {
        let text = shorten(&words(notice), most_text);
        let mut bytes = serde_json::to_vec(&Contents {
            v: 1,
            kind: notice.kind,
            workspace_id: &notice.workspace_id,
            chat_id: &notice.chat_id,
            tag,
            title: &title,
            project: &project,
            text: &text,
        })?;
        // Quotes and backslashes take two bytes in JSON.
        if bytes.len() <= MOST_BYTES || most_text == 0 {
            bytes.resize(bytes.len().next_multiple_of(BLOCK), b' ');
            return Ok(bytes);
        }
        most_text /= 2;
    }
}

fn words(notice: &PushNotice) -> String {
    match notice.kind {
        PushKind::Approval => format!("Waits for your approval: {}", notice.message),
        PushKind::TurnCompleted => String::from("The agent has finished."),
        PushKind::Error => format!("Error: {}", notice.message),
        PushKind::Pilot => notice.message.clone(),
    }
}

/// One line of at most `most` bytes.
fn shorten(text: &str, most: usize) -> String {
    let mut line = String::new();
    for word in text.split(|c: char| c.is_whitespace() || c.is_control()) {
        if word.is_empty() {
            continue;
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
        if line.len() > most {
            let end = line.floor_char_boundary(most.saturating_sub('…'.len_utf8()));
            line.truncate(end);
            line.push('…');
            break;
        }
    }
    line
}

/// Reads a message like the phone does.
#[cfg(test)]
pub(crate) fn open(key: &str, message: &str) -> Option<serde_json::Value> {
    let key = Key::parse(key)?;
    let sealed = URL_SAFE_NO_PAD.decode(message).ok()?;
    let (nonce, text) = sealed.split_at_checked(12)?;
    let cipher = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &key.0).ok()?);
    let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
    let mut text = text.to_vec();
    let text = cipher
        .open_in_place(nonce, Aad::from(PURPOSE), &mut text)
        .ok()?;
    serde_json::from_slice(text).ok()
}
