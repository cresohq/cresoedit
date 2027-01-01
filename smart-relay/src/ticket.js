// What lets a device use the relay: a ticket that one of the allowed computers signed. The relay knows only the
// public IDs of those computers, so a new phone needs no registration here.
//
//   version (1) | computer's ID (32) | expires, seconds since 1970 (4, big endian) | device's ID (32) | signature (64)
//
// The device's ID is all zeros in an invitation, because nobody knows yet who uses it. Written by
// `crates/creso-smart/src/ticket.rs`.

import { fromBase64Url, isSame, verify } from "./bytes.js";

const VERSION = 1;
const SIGNED = 1 + 32 + 4 + 32;
const LENGTH = SIGNED + 64;
const DOMAIN = new TextEncoder().encode("cresoedit smart connect ticket v1\0");
const ANYONE = new Uint8Array(32);

/** Returns `{ host, device, expires }`, with `device` `null` for an invitation, or `null` when it is not valid. */
export async function readTicket(text, hosts, now) {
  const bytes = fromBase64Url(text);
  if (!bytes || bytes.length !== LENGTH || bytes[0] !== VERSION) return null;
  const host = bytes.slice(1, 33);
  const expires = new DataView(bytes.buffer, bytes.byteOffset).getUint32(33);
  if (expires <= now || !hosts.some((allowed) => isSame(allowed, host))) return null;
  const message = new Uint8Array(DOMAIN.length + SIGNED);
  message.set(DOMAIN);
  message.set(bytes.subarray(0, SIGNED), DOMAIN.length);
  if (!(await verify(host, message, bytes.subarray(SIGNED)))) return null;
  const device = bytes.slice(37, 69);
  return { host, device: isSame(device, ANYONE) ? null : device, expires };
}
