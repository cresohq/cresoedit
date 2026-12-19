// The time shown next to the author of a chat message. Kept free of DOM and other imports so
// it can be tested with `node --test`.

/** localStorage key of the "Message Times" switch in the menu (on unless set to "0"). */
export const MESSAGE_TIMES_KEY = "creso_remote_message_times";

/** Whether message times are shown, from the stored switch value (on by default). */
export function messageTimesEnabled(stored) {
  return stored !== "0";
}

function sameDay(a, b) {
  return (
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate()
  );
}

/**
 * Label for a message sent at `secs` (Unix seconds): only the time today, "Yesterday 14:32"
 * the day before, else the date and time. Empty when the message has no time.
 */
export function formatMessageTime(secs, now = new Date(), locale = undefined) {
  if (typeof secs !== "number" || !Number.isFinite(secs) || secs <= 0) return "";
  const at = new Date(secs * 1000);
  if (Number.isNaN(at.getTime())) return "";
  const time = at.toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" });
  if (sameDay(at, now)) return time;
  const yesterday = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1);
  if (sameDay(at, yesterday)) return `Yesterday ${time}`;
  const date = at.toLocaleDateString(locale, {
    day: "numeric",
    month: "short",
    ...(at.getFullYear() === now.getFullYear() ? {} : { year: "numeric" }),
  });
  return `${date} ${time}`;
}
