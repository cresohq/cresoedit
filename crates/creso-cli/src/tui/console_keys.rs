//! What the Windows console reports about keys, as the events the chat understands.
//!
//! The console tells every key twice (pressed and released), `@` on many keyboards as Ctrl+Alt,
//! an emoji as two halves, and pasted text as single keys, with Enter for every line. Taken as
//! typed, the first line of a pasted text would be sent.

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};

/// This many keys in one batch are a paste: nobody types that fast.
const PASTE_KEYS: usize = 3;

/// The keys of the console with a meaning of their own (`VK_…`).
mod code {
    pub(super) const BACK: u16 = 0x08;
    pub(super) const TAB: u16 = 0x09;
    pub(super) const RETURN: u16 = 0x0D;
    pub(super) const SHIFT: u16 = 0x10;
    pub(super) const CONTROL: u16 = 0x11;
    pub(super) const ALT: u16 = 0x12;
    pub(super) const ESCAPE: u16 = 0x1B;
    pub(super) const PAGE_UP: u16 = 0x21;
    pub(super) const PAGE_DOWN: u16 = 0x22;
    pub(super) const END: u16 = 0x23;
    pub(super) const HOME: u16 = 0x24;
    pub(super) const LEFT: u16 = 0x25;
    pub(super) const UP: u16 = 0x26;
    pub(super) const RIGHT: u16 = 0x27;
    pub(super) const DOWN: u16 = 0x28;
    pub(super) const INSERT: u16 = 0x2D;
    pub(super) const DELETE: u16 = 0x2E;
    pub(super) const A: u16 = 0x41;
    pub(super) const Z: u16 = 0x5A;
    pub(super) const NUMPAD_0: u16 = 0x60;
    pub(super) const NUMPAD_9: u16 = 0x69;
    pub(super) const F1: u16 = 0x70;
    pub(super) const F24: u16 = 0x87;
}

/// A key as the console reports it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "the keys that are held down")]
pub(super) struct ConsoleKey {
    pub(super) is_down: bool,
    /// How often it was pressed, when it is held down.
    pub(super) repeat: u16,
    /// Which key it is (`VK_…`); 0 for text that no key makes.
    pub(super) code: u16,
    /// The UTF-16 unit it makes, or 0.
    pub(super) unit: u16,
    pub(super) shift: bool,
    pub(super) control: bool,
    pub(super) alt: bool,
}

/// Collects the keys that arrive together.
#[derive(Debug, Default)]
pub(super) struct Keys {
    /// The first half of a character. The other one may come in the next batch.
    half: Option<u16>,
    batch: Vec<KeyEvent>,
}

impl Keys {
    pub(super) fn add(&mut self, key: ConsoleKey) {
        if let Some(event) = self.read(key) {
            let times = usize::from(key.repeat.max(1));
            self.batch.extend(std::iter::repeat_n(event, times));
        }
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.batch.is_empty()
    }

    /// Whether what arrived until now looks like pasted text.
    pub(super) fn is_paste(&self) -> bool {
        self.batch.iter().rev().map_while(pasted).count() >= PASTE_KEYS
    }

    /// The events of the batch. Text that came at once is one paste.
    pub(super) fn take(&mut self) -> Vec<Event> {
        let batch = std::mem::take(&mut self.batch);
        batch
            .chunk_by(|left, right| pasted(left).is_some() && pasted(right).is_some())
            .flat_map(|run| {
                let text: String = run.iter().filter_map(pasted).collect();
                if run.len() >= PASTE_KEYS && !text.is_empty() {
                    vec![Event::Paste(text)]
                } else {
                    run.iter().copied().map(Event::Key).collect()
                }
            })
            .collect()
    }

    fn read(&mut self, key: ConsoleKey) -> Option<KeyEvent> {
        // A character typed by its number comes when Alt is released.
        let is_by_number = !key.is_down && key.code == code::ALT && key.unit != 0;
        if is_by_number {
            return self.character(key.unit).map(|ch| plain(KeyCode::Char(ch)));
        }
        if !key.is_down {
            return None;
        }
        let only_alt = key.alt && !key.control && !key.shift;
        if only_alt && (code::NUMPAD_0..=code::NUMPAD_9).contains(&key.code) {
            return None;
        }
        let mut modifiers = KeyModifiers::empty();
        modifiers.set(KeyModifiers::SHIFT, key.shift);
        modifiers.set(KeyModifiers::CONTROL, key.control);
        modifiers.set(KeyModifiers::ALT, key.alt);
        let named = match key.code {
            code::SHIFT | code::CONTROL | code::ALT => return None,
            code::BACK => KeyCode::Backspace,
            code::TAB if key.shift => KeyCode::BackTab,
            code::TAB => KeyCode::Tab,
            code::RETURN => KeyCode::Enter,
            code::ESCAPE => KeyCode::Esc,
            code::PAGE_UP => KeyCode::PageUp,
            code::PAGE_DOWN => KeyCode::PageDown,
            code::END => KeyCode::End,
            code::HOME => KeyCode::Home,
            code::LEFT => KeyCode::Left,
            code::UP => KeyCode::Up,
            code::RIGHT => KeyCode::Right,
            code::DOWN => KeyCode::Down,
            code::INSERT => KeyCode::Insert,
            code::DELETE => KeyCode::Delete,
            code::F1..=code::F24 => KeyCode::F(u8::try_from(key.code - code::F1 + 1).ok()?),
            _ => return self.text(key, modifiers),
        };
        self.half = None;
        Some(KeyEvent::new(named, modifiers))
    }

    /// A key that makes text, or a letter with Ctrl.
    fn text(&mut self, key: ConsoleKey, mut modifiers: KeyModifiers) -> Option<KeyEvent> {
        if key.unit >= 0x20 && key.unit != 0x7F {
            // AltGr is Ctrl+Alt. Together with a character, it only made that character.
            if key.control && key.alt {
                modifiers -= KeyModifiers::CONTROL | KeyModifiers::ALT;
            }
            let ch = self.character(key.unit)?;
            return Some(KeyEvent::new(KeyCode::Char(ch), modifiers));
        }
        self.half = None;
        // A line break and a tab in a text that no key makes.
        match key.unit {
            0x0A | 0x0D if key.code == 0 => return Some(plain(KeyCode::Enter)),
            0x09 if key.code == 0 => return Some(plain(KeyCode::Tab)),
            _ => {}
        }
        // AltGr and a key without a third character. It must not count as Ctrl+C.
        if key.alt {
            return None;
        }
        // Ctrl+C is the control character 3, and Ctrl+Shift+C on some keyboards nothing.
        let letter = if (code::A..=code::Z).contains(&key.code) {
            u8::try_from(key.code).ok()?.to_ascii_lowercase()
        } else {
            let number = u8::try_from(key.unit).ok().filter(|unit| *unit <= 26)?;
            b'a' + number.checked_sub(1)?
        };
        key.control
            .then(|| KeyEvent::new(KeyCode::Char(char::from(letter)), modifiers))
    }

    /// Joins the halves of a character outside the basic plane, such as an emoji.
    fn character(&mut self, unit: u16) -> Option<char> {
        match (unit, self.half.take()) {
            (0xD800..=0xDBFF, _) => {
                self.half = Some(unit);
                None
            }
            (0xDC00..=0xDFFF, Some(first)) => char::decode_utf16([first, unit]).next()?.ok(),
            _ => char::from_u32(u32::from(unit)),
        }
    }
}

const fn plain(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

/// The character of a key that can be part of a pasted text.
fn pasted(key: &KeyEvent) -> Option<char> {
    let is_plain = !key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    match key.code {
        KeyCode::Char(ch) if is_plain => Some(ch),
        KeyCode::Enter if key.modifiers.is_empty() => Some('\n'),
        KeyCode::Tab if key.modifiers.is_empty() => Some('\t'),
        // A line break of Unix.
        KeyCode::Char('j') if key.modifiers == KeyModifiers::CONTROL => Some('\n'),
        _ => None,
    }
}

#[cfg(windows)]
pub(super) use console::{read, report_size};

#[cfg(windows)]
mod console {
    use std::io;
    use std::thread;
    use std::time::Duration;

    use crossterm::event::Event;
    use crossterm_winapi::{Console, ConsoleMode, Handle, InputRecord, KeyEventRecord};

    use super::{ConsoleKey, Keys};

    /// Pause after which no more keys belong to a batch. The keys of a paste come within a tenth
    /// of a millisecond, and a held key repeats after 30 milliseconds.
    const TOGETHER: Duration = Duration::from_millis(8);
    /// A long paste may stop for a moment.
    const PASTE_GOES_ON: Duration = Duration::from_millis(50);

    /// `ENABLE_WINDOW_INPUT`: the console reports a new size of its window.
    const WINDOW_INPUT: u32 = 0x0008;

    /// Asks the console to report a new size of its window, or not any more.
    pub(in crate::tui) fn report_size(wanted: bool) -> io::Result<()> {
        let mode = ConsoleMode::from(Handle::current_in_handle()?);
        let flags = mode.mode()?;
        mode.set_mode(if wanted {
            flags | WINDOW_INPUT
        } else {
            flags & !WINDOW_INPUT
        })
    }

    /// Reads the console and gives its events to `send` until that says no.
    pub(in crate::tui) fn read(mut send: impl FnMut(Event) -> bool) -> io::Result<()> {
        let console = Console::from(Handle::current_in_handle()?);
        let mut keys = Keys::default();
        loop {
            let mut size = None;
            let mut records = vec![console.read_single_input_event()?];
            loop {
                for record in std::mem::take(&mut records) {
                    match record {
                        InputRecord::KeyEvent(record) => keys.add(key_of(&record)),
                        InputRecord::WindowBufferSizeEvent(resized) => size = Some(resized.size),
                        _ => {}
                    }
                }
                if keys.is_empty() {
                    break;
                }
                thread::sleep(if keys.is_paste() {
                    PASTE_GOES_ON
                } else {
                    TOGETHER
                });
                records = console.read_console_input()?;
                if records.is_empty() {
                    break;
                }
            }
            let resized = size.map(|size| {
                let cells = |cells| u16::try_from(cells).unwrap_or(0);
                Event::Resize(cells(size.x), cells(size.y))
            });
            if !keys.take().into_iter().chain(resized).all(&mut send) {
                return Ok(());
            }
        }
    }

    fn key_of(record: &KeyEventRecord) -> ConsoleKey {
        // `RIGHT_ALT_PRESSED | LEFT_ALT_PRESSED`, the same for Ctrl, and `SHIFT_PRESSED`.
        let has = |state| record.control_key_state.has_state(state);
        ConsoleKey {
            is_down: record.key_down,
            repeat: record.repeat_count,
            code: record.virtual_key_code,
            unit: record.u_char,
            shift: has(0x10),
            control: has(0x04 | 0x08),
            alt: has(0x01 | 0x02),
        }
    }
}

#[cfg(test)]
mod tests;
