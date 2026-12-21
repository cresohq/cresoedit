// Guards against sending the same message twice from the phone.
//
// Two ways a message went out twice on a flaky connection:
// - iOS dictation still running when Send clears the composer writes its final transcript back
//   into the field, and that text (often with filler words dropped) is sent again.
// - A request whose answer is lost looks failed, so the text comes back and is sent again.
// The composer asks before sending a near copy of a message it just sent, drops a dictation
// refill of the message it just sent, and retries a lost request with the same request ID so the
// server can ignore the second copy.

/** How long a sent message counts for the "send again?" question. */
export const REPEAT_WINDOW_MS = 120_000;
/** How long after sending a refill of the composer with the same text is dropped. */
export const REFILL_WINDOW_MS = 15_000;
/** Messages shorter than this (normalized) are never treated as an accidental copy. */
export const MIN_REPEAT_CHARS = 20;
/** Share of matching words from which two messages count as the same message. */
export const SAME_MESSAGE_RATIO = 0.9;
/** Waits before retrying a request that got no answer, in milliseconds. */
export const RETRY_DELAYS_MS = [1_000, 3_000];

/** Lowercase words without punctuation, the form both messages are compared in. */
export function messageWords(text) {
  return String(text || "")
    .toLowerCase()
    .split(/[^\p{L}\p{N}]+/u)
    .filter(Boolean);
}

/** Word-level edit distance between `a` and `b`. */
function wordDistance(a, b) {
  let previous = Array.from({ length: b.length + 1 }, (_, index) => index);
  for (let i = 1; i <= a.length; i += 1) {
    const current = [i];
    for (let j = 1; j <= b.length; j += 1) {
      const cost = a[i - 1] === b[j - 1] ? 0 : 1;
      current.push(Math.min(previous[j] + 1, current[j - 1] + 1, previous[j - 1] + cost));
    }
    previous = current;
  }
  return previous[b.length];
}

/**
 * Whether `text` is almost the same message as `sent` (`{ text, at }`): long enough, and at
 * least {@link SAME_MESSAGE_RATIO} of its words match in order.
 */
export function isSameMessage(sent, text) {
  if (!sent) return false;
  const a = messageWords(sent.text);
  const b = messageWords(text);
  if (a.join(" ").length < MIN_REPEAT_CHARS || b.join(" ").length < MIN_REPEAT_CHARS) {
    return false;
  }
  const longest = Math.max(a.length, b.length);
  return 1 - wordDistance(a, b) / longest >= SAME_MESSAGE_RATIO;
}

/** Whether sending `text` at `now` repeats `sent` closely enough to ask first. */
export function isLikelyRepeat(sent, text, now) {
  return Boolean(sent) && now - sent.at <= REPEAT_WINDOW_MS && isSameMessage(sent, text);
}

/** Whether a composer value appearing at `now` is the just-sent message written back. */
export function isRefillOfSent(sent, value, now) {
  return Boolean(sent) && now - sent.at <= REFILL_WINDOW_MS && isSameMessage(sent, value);
}

/**
 * A request without an HTTP status never got an answer, and a 503/504 means CresoEdit did not
 * answer in time: in both cases the message may or may not have arrived.
 */
export function isUnanswered(err) {
  return err?.status === undefined || err.status === 503 || err.status === 504;
}

/** A random ID the server uses to ignore a repeated copy of one request. */
export function newRequestId(random = globalThis.crypto) {
  if (typeof random?.randomUUID === "function") return random.randomUUID();
  const bytes = new Uint8Array(16);
  random.getRandomValues(bytes);
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

/**
 * Runs `send` and repeats it after each of `delays` while it fails without an answer. `send`
 * must reuse one request ID, so a repeat of a request that did arrive is ignored by the server.
 */
export async function sendWithRetry(send, delays = RETRY_DELAYS_MS, wait = sleep) {
  for (const delay of delays) {
    try {
      return await send();
    } catch (err) {
      if (!isUnanswered(err)) throw err;
      await wait(delay);
    }
  }
  return send();
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}
