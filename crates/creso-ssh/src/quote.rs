//! Shell quoting for command lines sent to an SSH host.
//!
//! `ssh host <command>` hands `<command>` to the remote user's login shell as one string.
//! CresoEdit always runs its own scripts through `sh -c '<script>'`, so only that outer
//! argument has to survive the login shell. POSIX shells and `fish` treat single quotes
//! differently, so the quoting depends on [`LoginShell`].

/// Family of the remote user's login shell, which parses the command line `ssh` sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LoginShell {
    /// `sh`, `bash`, `zsh`, `dash`, `ksh`: no escapes inside single quotes.
    #[default]
    Posix,
    /// `fish`: `\\` and `\'` are escapes inside single quotes.
    Fish,
    /// `csh`/`tcsh`: cannot carry multi-line scripts safely; CresoEdit refuses these hosts.
    Csh,
}

impl LoginShell {
    /// Classifies a login shell from its path (`/usr/bin/fish` → [`Self::Fish`]).
    pub fn from_shell_path(shell: &str) -> Self {
        let name = shell.trim().rsplit('/').next().unwrap_or_default();
        match name {
            "fish" => Self::Fish,
            "csh" | "tcsh" => Self::Csh,
            _ => Self::Posix,
        }
    }

    /// Quotes `text` as one word for this login shell.
    pub fn quote(self, text: &str) -> String {
        match self {
            Self::Posix | Self::Csh => sh_quote(text),
            Self::Fish => fish_quote(text),
        }
    }
}

/// Quotes `text` as a single POSIX shell word: `it's` → `'it'\''s'`.
pub fn sh_quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    for c in text.chars() {
        if c == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(c);
        }
    }
    quoted.push('\'');
    quoted
}

/// Quotes `text` as a single `fish` word.
fn fish_quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    for c in text.chars() {
        if c == '\'' || c == '\\' {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('\'');
    quoted
}

/// Joins `words` into one POSIX command line, quoting each word.
pub fn sh_join<S: AsRef<str>>(words: &[S]) -> String {
    words
        .iter()
        .map(|word| sh_quote(word.as_ref()))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn sh_echo(script: &str) -> Option<String> {
        let output = Command::new("/bin/sh")
            .arg("-c")
            .arg(script)
            .output()
            .ok()?;
        String::from_utf8(output.stdout).ok()
    }

    #[test]
    fn posix_quoting_survives_the_shell() {
        for text in [
            "plain",
            "it's",
            "a b\tc",
            "$HOME `id` \"x\" \\n",
            "",
            "'''",
            "line\nbreak",
        ] {
            let script = format!("printf %s {}", sh_quote(text));
            assert_eq!(sh_echo(&script).as_deref(), Some(text), "{text:?}");
        }
        assert_eq!(sh_join(&["git", "-C", "/a b"]), "'git' '-C' '/a b'");
    }

    #[test]
    fn fish_quoting_escapes_backslashes_and_quotes() {
        assert_eq!(LoginShell::Fish.quote(r"a\b'c"), r"'a\\b\'c'");
        assert_eq!(LoginShell::Posix.quote("a'b"), r"'a'\''b'");
    }

    #[test]
    fn classifies_login_shells() {
        assert_eq!(
            LoginShell::from_shell_path("/usr/bin/fish\n"),
            LoginShell::Fish
        );
        assert_eq!(LoginShell::from_shell_path("/bin/tcsh"), LoginShell::Csh);
        assert_eq!(LoginShell::from_shell_path("/bin/zsh"), LoginShell::Posix);
        assert_eq!(LoginShell::from_shell_path(""), LoginShell::Posix);
    }
}
