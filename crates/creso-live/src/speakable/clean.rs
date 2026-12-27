//! Removes from one sentence what only makes sense on a screen.

/// Longest hexadecimal word still read out; longer ones are commit hashes and IDs.
const LONGEST_HEX: usize = 10;

/// The sentence without Markdown, or `None` when nothing is left to say.
pub(super) fn clean(sentence: &str) -> Option<String> {
    let text = strip_line_marker(sentence.trim());
    let text = replace_links(text);
    let mut words = Vec::new();
    for word in text.split_whitespace() {
        let word = clean_word(word);
        if !word.is_empty() {
            words.push(word);
        }
    }
    let spoken = words.join(" ");
    spoken.chars().any(char::is_alphanumeric).then_some(spoken)
}

/// Removes a heading, quote, or list marker.
fn strip_line_marker(line: &str) -> &str {
    let line = line.trim_start_matches('>').trim_start();
    let line = line.trim_start_matches('#').trim_start();
    let bullet = ["- ", "* ", "+ ", "• "]
        .into_iter()
        .find_map(|marker| line.strip_prefix(marker));
    let line = bullet.unwrap_or(line).trim_start();
    let line = ["[ ] ", "[x] ", "[X] "]
        .into_iter()
        .find_map(|marker| line.strip_prefix(marker))
        .unwrap_or(line);
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let rest = line.get(digits..).unwrap_or_default();
    if (1..=2).contains(&digits)
        && let Some(item) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "))
        && bullet.is_none()
        && item.starts_with(|ch: char| ch.is_uppercase() || matches!(ch, '*' | '`' | '['))
    {
        return item;
    }
    line
}

/// Replaces `[text](address)` and `![text](address)` by the text.
fn replace_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let (before, from_open) = rest.split_at(open);
        let link = from_open.split_once("](").and_then(|(label, tail)| {
            let (_, after) = tail.split_once(')')?;
            Some((label.get(1..)?, after))
        });
        if let Some((label, after)) = link {
            out.push_str(before.strip_suffix('!').unwrap_or(before));
            out.push_str(label);
            rest = after;
        } else {
            out.push_str(before);
            out.push('[');
            rest = from_open.get(1..).unwrap_or_default();
        }
    }
    out.push_str(rest);
    out
}

fn clean_word(word: &str) -> String {
    let bare = word.trim_matches(['<', '>', '(', ')', '`', '*', '"']);
    if bare.starts_with("https://") || bare.starts_with("http://") {
        let end = word.trim_end_matches(['>', ')', '`', '*', '"']);
        let mark = end
            .chars()
            .next_back()
            .filter(|ch| matches!(ch, '.' | ',' | '!' | '?'));
        return mark.map_or_else(|| String::from("Link"), |mark| format!("Link{mark}"));
    }
    let core = bare.trim_end_matches(['.', ',', ':', ';', '!', '?']);
    if core.len() > LONGEST_HEX
        && core.bytes().all(|byte| byte.is_ascii_hexdigit())
        && core.bytes().any(|byte| byte.is_ascii_digit())
    {
        return String::new();
    }
    let word = if is_path(core) {
        let name = core
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(core);
        word.replacen(core, name, 1)
    } else {
        word.to_owned()
    };
    let mut out = String::with_capacity(word.len());
    for ch in word.chars() {
        match ch {
            '*' | '`' | '~' | '#' | '|' | '\\' => {}
            '_' => out.push(' '),
            '→' | '⇒' => out.push(','),
            ch if is_symbol(ch) => {}
            ch => out.push(ch),
        }
    }
    out.trim().to_owned()
}

/// Whether a word is a path, unlike "und/oder" or "24/7".
fn is_path(word: &str) -> bool {
    let slashes = word.matches('/').count();
    let last = word.rsplit('/').next().unwrap_or_default();
    let has_extension = last
        .rsplit_once('.')
        .is_some_and(|(_, end)| !end.is_empty() && end.chars().all(char::is_alphanumeric));
    slashes > 0 && (slashes > 1 || has_extension || word.starts_with(['/', '~', '.']))
}

/// Emoji and decorative symbols.
const fn is_symbol(ch: char) -> bool {
    matches!(ch as u32, 0x2190..=0x21FF | 0x2300..=0x27BF | 0x2B00..=0x2BFF | 0xFE00..=0xFE0F | 0x1F000..=0x1FAFF | 0x200D)
}
