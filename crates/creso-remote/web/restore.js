// "Restore Chat to Active" in an archived chat: one request per tap, and a failed request is
// shown instead of being dropped.

/**
 * Sends the restore request for `button`. The button stays disabled while the request runs, so
 * repeated taps send one command. On failure it is enabled again and the error is shown.
 * Resolves to `true` when the host accepted the restore.
 */
export async function runRestore(button, restore, showError) {
  if (button.disabled) return false;
  button.disabled = true;
  try {
    await restore();
  } catch (err) {
    button.disabled = false;
    showError(err?.message || "Could not restore the chat");
    return false;
  }
  return true;
}
