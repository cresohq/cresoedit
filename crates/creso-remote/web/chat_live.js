/**
 * Live updates of the open chat: the host sends only what changed since the state this page has.
 */

/**
 * Returns `value` with a patch from the host applied (format: `src/live/patch.rs`). Never changes
 * `value` itself; unchanged parts are shared. Throws when the patch does not fit.
 */
export function applyPatch(value, patch) {
  if ("v" in patch) return patch.v;
  if ("a" in patch) {
    if (typeof value !== "string") throw new Error("Patch does not fit: expected a string");
    return value + patch.a;
  }
  if ("o" in patch) {
    if (value === null || typeof value !== "object" || Array.isArray(value)) {
      throw new Error("Patch does not fit: expected an object");
    }
    const next = { ...value };
    for (const key of patch.x || []) delete next[key];
    for (const [key, entry] of Object.entries(patch.o)) next[key] = applyPatch(next[key], entry);
    return next;
  }
  if ("l" in patch) {
    if (!Array.isArray(value)) throw new Error("Patch does not fit: expected a list");
    const next = value.slice(0, patch.n);
    for (const [index, entry] of patch.l) next[index] = applyPatch(next[index], entry);
    if (next.length !== patch.n) throw new Error("Patch does not fit: wrong list length");
    return next;
  }
  throw new Error("Unknown patch");
}

/** Follows the open chat over the socket. `send` sends one command. */
export class LiveChat {
  constructor(send) {
    this.send = send;
    /** Whether the host sends chat differences (older hosts send every chat in full). */
    this.supported = false;
    this.watch = 0;
    this.target = null; // { workspaceId, chatId }
    this.detail = null; // the chat exactly as the host knows it, without local changes
  }

  /** Follows a chat from the `detail` loaded with `base`; without `base` the host sends it all. */
  follow(workspaceId, chatId, detail = null, base = null) {
    if (!this.supported) return;
    this.watch += 1;
    this.target = { workspaceId, chatId };
    this.detail = base ? detail : null;
    this.send({
      type: "watch_chat",
      watch: this.watch,
      workspace_id: workspaceId,
      chat_id: chatId,
      base,
    });
  }

  stop() {
    this.target = null;
    this.detail = null;
    this.send({ type: "unwatch_chat" });
  }

  /**
   * Applies a `chat_delta` event while `open` is the chat on screen. Returns its new detail, or
   * `null` when there is nothing to show: a late update of an earlier chat, or a chat that was
   * closed (the host is told to stop).
   */
  receive(event, open) {
    if (event.watch !== this.watch || !this.target) return null;
    const { workspaceId, chatId } = this.target;
    if (open?.workspaceId !== workspaceId || open?.chatId !== chatId) {
      this.stop();
      return null;
    }
    try {
      this.detail = applyPatch(this.detail, event.patch);
    } catch {
      // Start over with the whole chat.
      this.follow(workspaceId, chatId);
      return null;
    }
    this.send({ type: "confirm_chat", watch: event.watch, seq: event.seq });
    return this.detail;
  }
}
