//! The prompts that were taken, so that none is sent twice.

use super::RemoteBridge;
use crate::server::prompt_dedup::{COMPUTER_REQUEST, SentPrompts};

/// Names the request `number` of the session `session` of another computer.
#[must_use]
pub fn computer_request(session: &str, number: u64) -> String {
    format!("{COMPUTER_REQUEST}{session}\n{number}")
}

impl RemoteBridge {
    pub(crate) fn prompts(&self) -> &SentPrompts {
        &self.inner.sent_prompts
    }

    /// The request IDs of recent prompts, for the program that serves the phones next.
    #[must_use]
    pub fn sent_prompts(&self) -> Vec<String> {
        self.inner.sent_prompts.all()
    }

    /// Takes over the request IDs of the program that served the phones before.
    pub fn remember_prompts(&self, prompts: Vec<String>) {
        let now = std::time::Instant::now();
        for prompt in prompts {
            self.inner.sent_prompts.first_time(&prompt, now);
        }
    }

    /// Whether the prompt with this request ID was taken.
    #[must_use]
    pub fn knows_prompt(&self, prompt: &str) -> bool {
        self.inner.sent_prompts.contains(prompt)
    }

    /// Forgets a request ID, because the prompt was not taken after all.
    pub fn forget_prompt(&self, prompt: &str) {
        self.inner.sent_prompts.forget(prompt);
    }
}
