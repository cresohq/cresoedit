// The author shown above a chat message. Kept free of DOM and other imports so it can be
// tested with `node --test`.

/** Display names of the host's providers, keyed by their stored id (`ProviderId::as_str`). */
export const PROVIDER_NAMES = {
  antigravity: "Antigravity",
  codex: "Codex",
  cursor: "Cursor",
  claude: "Claude Code",
  opencode: "OpenCode",
  pi: "Pi",
  copilot: "Copilot",
  qwen: "Qwen Code",
  grok: "Grok",
};

/**
 * Author label of `msg`: "You" for prompts, and for replies the provider that wrote them.
 * Replies from older hosts or chats carry no provider and show `chatProviderLabel`.
 */
export function messageAuthor(msg, chatProviderLabel) {
  if ((msg?.role || "").toLowerCase() === "user") return "You";
  const provider = msg?.provider;
  if (typeof provider === "string" && Object.hasOwn(PROVIDER_NAMES, provider)) {
    return PROVIDER_NAMES[provider];
  }
  return chatProviderLabel || "Assistant";
}
