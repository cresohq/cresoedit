//! Protocol transport and backend adapters for CLI agents.

pub(crate) mod acp;
pub(crate) mod codex;
mod json_text;
pub(crate) mod jsonrpc;
pub(crate) mod leftover;
mod mcp_call;
pub(crate) mod owner;
mod transport;

fn truncate_preview(text: &str, max_chars: usize) -> String {
    if let Some((end, _)) = text.char_indices().nth(max_chars) {
        text.get(..end)
            .map_or_else(String::new, |prefix| format!("{prefix}…"))
    } else {
        text.to_owned()
    }
}

fn tool_output_preview(text: &str) -> String {
    truncate_preview(text, 600)
}
