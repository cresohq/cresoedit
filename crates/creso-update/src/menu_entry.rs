//! The menu entry of a `.tar.gz` install.
//!
//! The archive does not know where it is unpacked, so its entry calls plain `cresoedit`. That
//! only works when the `PATH` of the desktop session names the folder, so `CresoEdit` fills in
//! the full path itself.

use std::fs;
use std::path::Path;

use tracing::{info, warn};

use crate::install::{Installation, PackageKind};

const PROGRAM: &str = "cresoedit";

/// Writes the full path of the program into the menu entry of a `.tar.gz` install.
///
/// Other installs, entries that name an existing program, and entries with a command of the user's
/// own stay as they are. Blocks on the disk: background only.
pub fn repair_menu_entry(installation: &Installation) {
    if installation.kind != PackageKind::Tarball {
        return;
    }
    // The target is `<prefix>/lib/cresoedit`.
    let Some(prefix) = installation.target.parent().and_then(Path::parent) else {
        return;
    };
    let entry = prefix.join("share/applications/cresoedit.desktop");
    match repair(&entry, &prefix.join("bin").join(PROGRAM)) {
        Ok(true) => info!(path = %entry.display(), "Wrote the full path into the menu entry"),
        Ok(false) => {}
        Err(err) => warn!(path = %entry.display(), %err, "Could not update the menu entry"),
    }
}

/// Whether the entry was changed.
fn repair(entry: &Path, program: &Path) -> std::io::Result<bool> {
    // A dotfile manager may link the entry: replace the file, not the link.
    let entry = match entry.canonicalize() {
        Ok(entry) => entry,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err),
    };
    let text = fs::read_to_string(&entry)?;
    let Some(text) = with_full_path(&text, program) else {
        return Ok(false);
    };
    if !program.is_file() {
        return Ok(false);
    }
    // Desktops watch the folder: a rename never shows them half a file.
    let partial = entry.with_extension("desktop.part");
    let written = fs::write(&partial, text)
        .and_then(|()| fs::set_permissions(&partial, fs::metadata(&entry)?.permissions()))
        .and_then(|()| fs::rename(&partial, &entry));
    if written.is_err() {
        let _ = fs::remove_file(&partial);
    }
    written.map(|()| true)
}

/// The entry with every `Exec=cresoedit …` calling `program`, also when it still names the place
/// the archive was moved away from.
///
/// `None` when there is none, or when the path cannot be written in an entry.
fn with_full_path(text: &str, program: &Path) -> Option<String> {
    let command = exec_quoted(program.to_str()?)?;
    let mut changed = false;
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| {
            let arguments = line
                .strip_prefix("Exec=")
                .and_then(split_program)
                .filter(|(old, _)| old == PROGRAM || is_stale(Path::new(old)))
                .map(|(_, arguments)| arguments);
            arguments.map_or_else(
                || line.to_owned(),
                |arguments| {
                    changed = true;
                    format!("Exec={command}{arguments}")
                },
            )
        })
        .collect();
    changed.then(|| lines.join("\n"))
}

/// The program of an `Exec` value and the arguments behind it. `None` for a quoted program with
/// escaped characters, which is left as it is.
fn split_program(value: &str) -> Option<(String, &str)> {
    let (program, arguments) = match value.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"')?,
        None => value.split_at(value.find([' ', '\r']).unwrap_or(value.len())),
    };
    (!program.contains('\\')).then(|| (program.replace("%%", "%"), arguments))
}

/// Whether `program` is the full path of a `CresoEdit` that is gone.
fn is_stale(program: &Path) -> bool {
    program.is_absolute() && program.ends_with("bin/cresoedit") && !program.exists()
}

/// `path` as the program of an `Exec` line (Desktop Entry Specification, "The Exec key").
///
/// A quoted argument escapes four characters with a backslash, and the value as a whole escapes
/// each backslash once more. `None` for a path the specification does not allow.
fn exec_quoted(path: &str) -> Option<String> {
    if path.contains('=') || path.chars().any(char::is_control) {
        return None;
    }
    if path
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-+".contains(c))
    {
        return Some(path.to_owned());
    }
    let mut quoted = String::from("\"");
    for c in path.chars() {
        match c {
            '"' | '`' | '$' => quoted.push_str("\\\\"),
            '\\' => quoted.push_str("\\\\\\"),
            '%' => quoted.push('%'),
            _ => {}
        }
        quoted.push(c);
    }
    quoted.push('"');
    Some(quoted)
}

#[cfg(test)]
mod tests;
