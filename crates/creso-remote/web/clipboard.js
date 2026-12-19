// Copying text to the phone's clipboard. `navigator.clipboard` exists only in a secure context
// (HTTPS or localhost), but the Companion is usually opened over plain `http://<LAN-IP>`, so a
// hidden-textarea `execCommand("copy")` fallback covers that case.

/**
 * Copies `text` and resolves to `true` on success. Call it directly from a tap handler: the
 * fallback runs synchronously before the first `await`, while the user gesture is still active.
 * `env` is the global scope (injectable for tests).
 */
export async function copyText(text, env = globalThis) {
  const clipboard = env.isSecureContext ? env.navigator?.clipboard : undefined;
  if (typeof clipboard?.writeText !== "function") {
    return legacyCopy(text, env.document);
  }
  try {
    await clipboard.writeText(text);
    return true;
  } catch {
    return legacyCopy(text, env.document);
  }
}

/**
 * Copies through a temporary off-screen `<textarea>` and `document.execCommand("copy")`.
 * Returns `false` when the browser refuses.
 */
export function legacyCopy(text, doc) {
  if (!doc?.body || typeof doc.execCommand !== "function") return false;
  const area = doc.createElement("textarea");
  area.value = text;
  // `readonly` keeps the iOS keyboard closed; 16px avoids the iOS zoom on focus.
  area.setAttribute("readonly", "");
  area.setAttribute("aria-hidden", "true");
  Object.assign(area.style, {
    position: "fixed",
    top: "0",
    left: "-9999px",
    opacity: "0",
    fontSize: "16px",
  });
  doc.body.appendChild(area);
  try {
    area.focus({ preventScroll: true });
    area.select();
    // iOS ignores `select()` alone.
    area.setSelectionRange(0, text.length);
    return doc.execCommand("copy") === true;
  } catch {
    return false;
  } finally {
    area.remove();
  }
}
