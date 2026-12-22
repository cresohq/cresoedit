//! Passwords and key passphrases typed once per connection.
//!
//! OpenSSH for Windows cannot share one login between commands, so every command logs in
//! again. The answers to password and passphrase prompts that led to a successful login are
//! kept in memory for that connection and given to the same prompt of later logins, as a shared
//! login does on Unix. Any other prompt of a later login (a one-time code, a changed host key)
//! is refused: the connect dialog is gone by then, and the command fails instead of waiting.
//! Only prompts that say whose password or which key they ask for are reused: a bare
//! `Password:` (older servers, or a jump host on the way) could belong to another host.
//! Nothing is written to disk or logged; the answers go when the connection closes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use super::{AskpassHandler, AskpassRequest, PromptKind};

/// The answers of one connection, by prompt text.
#[derive(Default)]
pub(crate) struct Remembered {
    /// Answers typed during the login, kept once it succeeded.
    typed: Mutex<HashMap<String, String>>,
    /// Answers later logins reuse.
    kept: Mutex<HashMap<String, String>>,
}

impl std::fmt::Debug for Remembered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Remembered").finish_non_exhaustive()
    }
}

impl Remembered {
    /// Keeps the answers typed during a login that succeeded.
    pub(crate) fn login_succeeded(&self) {
        let typed = std::mem::take(&mut *self.typed.lock().unwrap_or_else(PoisonError::into_inner));
        self.kept
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(typed);
    }

    fn kept(&self, prompt: &str) -> Option<String> {
        self.kept
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(prompt)
            .cloned()
    }
}

/// Whether the answer to `request` may be given again: a password for a named `user@host` or
/// the passphrase of a named key, not a host key question, a one-time code, or a bare prompt.
pub(crate) fn reusable(request: &AskpassRequest) -> bool {
    if request.kind != PromptKind::Secret {
        return false;
    }
    let prompt = request.prompt.to_ascii_lowercase();
    let words = prompt_words(&prompt);
    let has = |word: &str| words.iter().any(|w| w == word);
    let secret = (has("password") && prompt.contains('@'))
        || (has("passphrase") && prompt.contains("for key"));
    let one_time = ["code", "otp", "token", "verification", "pin", "passcode"]
        .iter()
        .any(|word| has(word))
        || words.windows(2).any(|pair| pair == ["one", "time"]);
    secret && !one_time
}

/// The words of a prompt without its names: `user@host` parts and quoted key paths can contain
/// any word (`me@spinnaker`, `'C:\Users\Opinion\.ssh\id'`) and say nothing about the kind.
fn prompt_words(prompt: &str) -> Vec<String> {
    let without_hosts: Vec<&str> = prompt
        .split_whitespace()
        .filter(|token| !token.contains('@'))
        .collect();
    let mut text = String::new();
    let mut quoted = false;
    for c in without_hosts.join(" ").chars() {
        match c {
            // A quote opens with ' or ` and closes with '.
            '\'' | '`' => quoted = !quoted,
            _ if quoted => {}
            _ => text.push(c),
        }
    }
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The handler for the first login: asks the user and notes reusable answers. The last answer
/// to a prompt counts, so a mistyped password that was asked again is not kept.
pub(crate) fn recording(user: AskpassHandler, remembered: Arc<Remembered>) -> AskpassHandler {
    Arc::new(move |request: AskpassRequest| {
        let keep = reusable(&request).then(|| request.prompt.clone());
        let answer = user(request)?;
        if let Some(prompt) = keep {
            remembered
                .typed
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(prompt, answer.clone());
        }
        Some(answer)
    })
}

/// The handler for later logins: answers a kept prompt from memory and refuses everything else.
pub(crate) fn replaying(remembered: Arc<Remembered>) -> AskpassHandler {
    Arc::new(move |request: AskpassRequest| {
        reusable(&request)
            .then(|| remembered.kept(&request.prompt))
            .flatten()
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn counting(answers: &'static [&'static str]) -> (AskpassHandler, Arc<AtomicUsize>) {
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        let handler: AskpassHandler = Arc::new(move |_| {
            let n = count.fetch_add(1, Ordering::SeqCst);
            answers.get(n).map(|answer| (*answer).to_owned())
        });
        (handler, asked)
    }

    fn ask(handler: &AskpassHandler, prompt: &str) -> Option<String> {
        handler(AskpassRequest::new("devbox", prompt))
    }

    #[test]
    fn only_passwords_and_passphrases_are_reused() {
        let reused = |prompt| reusable(&AskpassRequest::new("devbox", prompt));
        assert!(reused("me@devbox's password: "));
        assert!(reused(
            "Enter passphrase for key 'C:\\Users\\me/.ssh/id_ed25519': "
        ));
        assert!(reused("(me@devbox) Password: "));
        // Names that contain one-time words are names, not the kind of prompt.
        assert!(reused("me@spinnaker's password: "));
        assert!(reused("dev@vscode-box's password: "));
        assert!(reused("(otp@token-host) Password: "));
        assert!(reused(
            "Enter passphrase for key 'C:\\Users\\Opinion\\.ssh\\id_pin': "
        ));
        assert!(!reused("(me@devbox) Verification code: "));
        assert!(!reused("(me@devbox) One-time password: "));
        // A bare prompt names no host: a jump host on the way may ask the same.
        assert!(!reused("Password: "));
        assert!(!reused("Enter passphrase: "));
        assert!(!reused("Verification code: "));
        assert!(!reused("One-time password (OATH) for `me': "));
        assert!(!reused("Enter PIN for ECDSA-SK key: "));
        assert!(!reused(
            "Are you sure you want to continue connecting (yes/no)? "
        ));
    }

    #[test]
    fn a_login_that_succeeded_answers_later_logins_from_memory() {
        let (user, asked) = counting(&["wrong", "right", "code-1"]);
        let remembered = Arc::new(Remembered::default());
        let login = recording(user, Arc::clone(&remembered));
        // Mistyped first, asked again, then the right one: only the last one is kept.
        assert_eq!(
            ask(&login, "me@devbox's password: ").as_deref(),
            Some("wrong")
        );
        assert_eq!(
            ask(&login, "me@devbox's password: ").as_deref(),
            Some("right")
        );
        assert_eq!(
            ask(&login, "Verification code: ").as_deref(),
            Some("code-1")
        );
        remembered.login_succeeded();
        let later = replaying(remembered);
        assert_eq!(
            ask(&later, "me@devbox's password: ").as_deref(),
            Some("right")
        );
        assert_eq!(
            ask(&later, "me@devbox's password: ").as_deref(),
            Some("right")
        );
        // One-time codes and host key questions of later logins are refused, never replayed.
        assert_eq!(ask(&later, "Verification code: "), None);
        assert_eq!(ask(&later, "continue connecting (yes/no)? "), None);
        assert_eq!(asked.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn nothing_is_kept_before_the_login_succeeded() {
        let (user, asked) = counting(&["typed"]);
        let remembered = Arc::new(Remembered::default());
        let login = recording(user, Arc::clone(&remembered));
        assert_eq!(
            ask(&login, "me@devbox's password: ").as_deref(),
            Some("typed")
        );
        // The login has not succeeded: later logins have nothing to give.
        let later = replaying(Arc::clone(&remembered));
        assert_eq!(ask(&later, "me@devbox's password: "), None);
        assert_eq!(asked.load(Ordering::SeqCst), 1);
    }
}
