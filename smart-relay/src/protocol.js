// The relay protocol of iroh, version 3 (`iroh-relay` 1.7.0, `src/protos/`): one frame per binary WebSocket message.
// The frames are numbers below 64, so each is one byte.

import { deriveKey } from "./blake3.js";
import { verify } from "./bytes.js";

export const PROTOCOL = "iroh-relay-v3";
/** The longest frame a client may send. */
export const MOST_FRAME_BYTES = 64 * 1024;

const CHALLENGE = 0;
const CLIENT_AUTH = 1;
const CONFIRMS = 2;
const DENIES = 3;
const TO_RELAY = 4;
const TO_RELAY_BATCH = 5;
const TO_CLIENT = 6;
const TO_CLIENT_BATCH = 7;
const GONE = 8;
const PING = 9;
const PONG = 10;
const STATUS = 13;

const ID = 32;
const SIGNATURE = 64;
const CHALLENGE_CONTEXT = "iroh-relay handshake v3 challenge signature";

export const STATUS_HEALTHY = 0;
export const STATUS_REPLACED = 1;
export const STATUS_TOO_FAST = 2;

function frame(type, ...parts) {
  const bytes = new Uint8Array(1 + parts.reduce((sum, part) => sum + part.length, 0));
  bytes[0] = type;
  let at = 1;
  for (const part of parts) {
    bytes.set(part, at);
    at += part.length;
  }
  return bytes;
}

export const challengeFrame = (challenge) => frame(CHALLENGE, challenge);
export const confirmsFrame = () => frame(CONFIRMS);
export const goneFrame = (id) => frame(GONE, id);
export const statusFrame = (status) => frame(STATUS, [status]);

/** `reason` is shown to the user by the client and has fewer than 128 ASCII characters. */
export function deniesFrame(reason) {
  const text = new TextEncoder().encode(reason);
  return frame(DENIES, [text.length], text);
}

/** The URL as iroh signs it: with a slash at the end, and without the default port. */
export function canonicalUrl(url) {
  return new URL("./", url).href.replace(/^ws/, "http");
}

/** The ID of the client when its answer to the challenge is right, otherwise `null`. */
export async function readAuth(bytes, challenge, relayUrl) {
  // The signature has its length in front.
  if (bytes.length !== 1 + ID + 1 + SIGNATURE || bytes[0] !== CLIENT_AUTH || bytes[1 + ID] !== SIGNATURE) return null;
  const id = bytes.slice(1, 1 + ID);
  const url = new TextEncoder().encode(relayUrl);
  const material = new Uint8Array(challenge.length + url.length);
  material.set(challenge);
  material.set(url, challenge.length);
  const isRight = await verify(id, deriveKey(CHALLENGE_CONTEXT, material), bytes.slice(1 + ID + 1));
  return isRight ? id : null;
}

/**
 * What a client says after the handshake. Returns `{ pong }`, `{ to }`, `{}` for what needs no answer, or `null` for
 * something a client may not send.
 */
export function readFrame(bytes) {
  const type = bytes[0];
  if (type === PING && bytes.length === 9) return { pong: frame(PONG, bytes.subarray(1)) };
  if (type === PONG && bytes.length === 9) return {};
  const head = type === TO_RELAY ? 1 : type === TO_RELAY_BATCH ? 3 : 0;
  if (head === 0 || bytes.length <= 1 + ID + head) return null;
  return { to: bytes.slice(1, 1 + ID) };
}

/** Makes the datagrams a client sent those the other one gets. Both frames have the same shape. */
export function forwardFrame(bytes, from) {
  bytes[0] = bytes[0] === TO_RELAY_BATCH ? TO_CLIENT_BATCH : TO_CLIENT;
  bytes.set(from, 1);
  return bytes;
}
