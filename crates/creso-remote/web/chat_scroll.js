// Auto-scroll of the chat timeline: it follows new messages until the reader scrolls up, and
// follows them again once the reader is back at the bottom or asks for the latest messages.

/** Within this distance of the bottom, the timeline counts as "at the bottom". */
export const AT_BOTTOM_PX = 20;
/** The "↓ Latest" button shows once the reader is this far above the bottom. */
export const JUMP_BUTTON_PX = 140;

/** Distance in pixels between the visible part of the timeline and its end. */
export function distanceFromBottom({ scrollTop, scrollHeight, clientHeight }) {
  return Math.max(0, scrollHeight - scrollTop - clientHeight);
}

/**
 * Whether the timeline keeps following new messages after a `scroll` event. Being at the bottom
 * wins over a smaller `scrollTop`: when the queue strip below shrinks or the timeline is rebuilt,
 * the browser clamps `scrollTop` downward while the timeline still ends at the bottom, and that
 * must not stop auto-scroll. Only scrolling up away from the bottom does.
 */
export function autoScrollAfterScroll(metrics, lastScrollTop, autoScroll) {
  if (distanceFromBottom(metrics) <= AT_BOTTOM_PX) return true;
  if (metrics.scrollTop < lastScrollTop - 2) return false;
  return autoScroll;
}

/** Whether the "↓ Latest" button is hidden for these scroll metrics. */
export function jumpButtonHidden(metrics) {
  return distanceFromBottom(metrics) < JUMP_BUTTON_PX;
}

/**
 * Follows new messages again and moves `timeline` to its end at once, for example after the
 * reader steered a queued message into the running turn. `scroll` holds `chatAutoScroll` and
 * `lastChatScrollTop`; `jumpButton` may be missing.
 */
export function pinToBottom(scroll, timeline, jumpButton) {
  scroll.chatAutoScroll = true;
  if (jumpButton) jumpButton.hidden = true;
  if (!timeline) return;
  timeline.scrollTop = timeline.scrollHeight;
  scroll.lastChatScrollTop = timeline.scrollTop;
}
