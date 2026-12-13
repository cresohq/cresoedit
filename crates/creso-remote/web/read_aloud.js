// Read aloud for finished assistant replies, using the phone browser's own voices
// (`speechSynthesis`). Nothing leaves the phone and nothing runs until the user taps.
//
// One message plays at a time: starting another one stops the previous one. The
// listener set with `setReadAloudListener` gets the playing key (or `null`) whenever
// that changes, so the page can update just the buttons instead of the timeline.

import { prepareSpeakableText, replyLanguage, speechLang, splitForSpeech } from "./speakable.js";

let active = null; // { key } of the message being read, or null
let listener = () => {};
let pageHideHooked = false;

/** Whether this browser can speak at all (the control is hidden otherwise). */
export function readAloudSupported() {
  return (
    typeof globalThis.speechSynthesis?.speak === "function" &&
    typeof globalThis.SpeechSynthesisUtterance === "function"
  );
}

/** Called with the playing key, or `null` when playback ends or stops. */
export function setReadAloudListener(fn) {
  listener = fn;
}

/** Key of the message being read aloud, or `null`. */
export function readAloudKey() {
  return active ? active.key : null;
}

/**
 * Starts reading `markdown` aloud under `key`, or stops it when `key` is already playing.
 *
 * Must run inside the tap handler: mobile Safari only lets a page speak from a user gesture.
 * Returns `"started"`, `"stopped"`, `"empty"` (nothing speakable, e.g. only code), or
 * `"failed"` (the browser refused to speak).
 */
export function toggleReadAloud(key, markdown) {
  if (active && active.key === key) {
    stopReadAloud();
    return "stopped";
  }
  // File names are read in the reply's language ("Cargo dot toml" / "Cargo Punkt toml"),
  // and a voice for that language reads them.
  const phoneLang = globalThis.navigator?.language ?? "";
  const language = replyLanguage(markdown, phoneLang);
  const lang = speechLang(language, phoneLang);
  const chunks = splitForSpeech(prepareSpeakableText(markdown, language));
  if (chunks.length === 0) return "empty";

  const synth = globalThis.speechSynthesis;
  const hadPrevious = active !== null;
  active = null;
  if (synth.speaking || synth.pending) synth.cancel();
  if (hadPrevious) listener(null);

  const session = { key };
  active = session;
  try {
    chunks.forEach((chunk, index) => {
      const utterance = new globalThis.SpeechSynthesisUtterance(chunk);
      // The browser picks its default voice for the reply's language.
      utterance.lang = lang;
      // Events of a stopped or replaced session are ignored.
      utterance.onerror = () => finish(session);
      if (index === chunks.length - 1) utterance.onend = () => finish(session);
      synth.speak(utterance);
    });
    // Chrome on Android can leave the queue paused after an earlier interruption.
    if (synth.paused) synth.resume();
  } catch {
    active = null;
    synth.cancel();
    return "failed";
  }
  hookPageHide();
  if (active === session) listener(key);
  return "started";
}

/** Stops whatever is being read aloud. */
export function stopReadAloud() {
  if (!active) return;
  active = null;
  globalThis.speechSynthesis.cancel();
  listener(null);
}

function finish(session) {
  if (active !== session) return;
  active = null;
  listener(null);
}

/** Stops speech when the page goes away (iOS would otherwise keep talking). */
function hookPageHide() {
  if (pageHideHooked || typeof globalThis.addEventListener !== "function") return;
  pageHideHooked = true;
  globalThis.addEventListener("pagehide", stopReadAloud);
}
