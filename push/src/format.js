// The one format of a message, for both systems.

/** Larger than any message of this format. */
export const MOST_BYTES = 4096;

/** The nonce in front of the encrypted text and the tag behind it. */
const AROUND_TEXT = 12 + 16;
/** The text is filled up to a multiple of this, so that its size says little about it. */
const STEP = 256;
/** Google and Apple take up to 4096 bytes, with everything around the message. */
const MOST_STEPS = 8;

const FIELDS = ['address', 'message', 'tag', 'to'];
// Neither has a character that could change the address a request goes to.
const ADDRESSES = {
  android: /^[A-Za-z0-9_-]{8,64}:[A-Za-z0-9_-]{80,400}$/,
  iphone: /^[0-9a-f]{64,200}$/,
  iphone_debug: /^[0-9a-f]{64,200}$/,
};
const TAG = /^[A-Za-z0-9_-]{22}$/;
const MESSAGE = /^[A-Za-z0-9_-]+$/;

const SIZES = new Set(
  Array.from({ length: MOST_STEPS }, (_, step) => Math.ceil((((step + 1) * STEP + AROUND_TEXT) * 4) / 3)),
);

/** The message in `text`, or `null` for anything else. */
export function readMessage(text) {
  let read;
  try {
    read = JSON.parse(text);
  } catch {
    return null;
  }
  if (typeof read !== 'object' || read === null || Array.isArray(read)) return null;
  if (Object.keys(read).sort().join() !== FIELDS.join()) return null;
  const { to, address, tag, message } = read;
  if (![to, address, tag, message].every((value) => typeof value === 'string')) return null;
  if (!Object.hasOwn(ADDRESSES, to) || !ADDRESSES[to].test(address)) return null;
  if (!TAG.test(tag) || !SIZES.has(message.length) || !MESSAGE.test(message)) return null;
  return { to, address, tag, message };
}
