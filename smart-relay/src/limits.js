// Each computer has limits of its own, and so has each of its devices. They keep a broken or greedy client from using up
// what the free plan gives all of them together (README.md). Somebody who makes many keys on purpose gets past them.

import { isSame, toHex } from "./bytes.js";

export const DAY_LIMITS = { messages: 200_000, bytes: 1024 * 1024 * 1024 };
/** One device cannot take the relay away from its computer and the other devices. */
export const DEVICE_LIMITS = { messages: 80_000, bytes: 256 * 1024 * 1024 };
/** Each saving is one of the 100,000 rows that all computers together may write in a day. */
const SAVE_EVERY = 100;
const nothing = () => ({ messages: 0, bytes: 0 });
const isBelow = (used, limits) => used.messages < limits.messages && used.bytes < limits.bytes;

/** The traffic of one day (UTC, like the limits of Cloudflare). Forgets what is not saved when the object sleeps: after
 * ten seconds without a message. While a device is connected, there is one more often. */
export class Budget {
  constructor(storage) {
    this.storage = storage;
    this.used = storage.kv.get("used") ?? { day: 0, ...nothing(), devices: {} };
    this.unsaved = 0;
  }

  turn(now) {
    const day = Math.floor(now / 86_400);
    if (this.used.day !== day) this.used = { day, ...nothing(), devices: {} };
  }

  /** Whether the computer with all its devices has something left, or one device when `name` has one (`nameOf`). */
  has(now, name) {
    this.turn(now);
    return isBelow(this.used, DAY_LIMITS) && (!name || isBelow(this.used.devices[name] ?? nothing(), DEVICE_LIMITS));
  }

  take(bytes, now, name) {
    if (!this.has(now, name)) {
      this.save();
      return false;
    }
    for (const used of name ? [this.used, (this.used.devices[name] ??= nothing())] : [this.used]) {
      used.messages += 1;
      used.bytes += bytes;
    }
    this.unsaved += 1;
    if (this.unsaved >= SAVE_EVERY) this.save();
    return true;
  }

  save() {
    if (this.unsaved === 0) return;
    this.unsaved = 0;
    this.storage.kv.put("used", this.used);
    // One alarm for the whole day.
    if (this.ends === this.used.day) return;
    this.ends = this.used.day;
    this.storage.setAlarm((this.used.day + 1) * 86_400_000);
  }
}

/** What the traffic of a connection counts for besides the computer: `null` for the computer itself. All that still
 * pair share one, because anybody with the invitation can have many keys. */
export function nameOf({ host, device }) {
  if (!device) return "invited";
  return isSame(device, host) ? null : toHex(device);
}

const INVITED_SECS = 300;

/** Whether the ticket of a connection has ended. A connection made with an invitation goes on for its pairing and a
 * little more. */
export const isOver = ({ device, expires }, now) => expires + (device ? 0 : INVITED_SECS) <= now;

const MOST_DEVICES = 15;
/** For the computer, for each device, and for all that pair. One is not enough: who comes from another network leaves a
 * connection behind for a while, and the chat manager asks a computer something while the editor is connected to it. */
const MOST_OF_ONE = 4;

/** Whether one more connection with this ticket fits in beside `others`. There is always a place for the computer, and
 * a device needs only one for all its connections. */
export function fitsIn(ticket, others) {
  const name = nameOf(ticket);
  const names = others.map(nameOf);
  const same = names.filter((other) => other === name).length;
  if (same >= MOST_OF_ONE) return false;
  if (name === null || (same > 0 && name !== "invited")) return true;
  const invited = names.filter((other) => other === "invited").length;
  const devices = new Set(names.filter((other) => other !== null && other !== "invited"));
  return devices.size + invited < MOST_DEVICES;
}

const SILENT_SECS = 45;

/** Whether a connection is gone without a word, as when a computer changes its network or sleeps: iroh sends a ping
 * every 15 seconds. */
export const isSilent = ({ seen }, now) => seen + SILENT_SECS < now;

/** Which of two connections with the same ID gets what is sent to it: the newer one, unless only the other one still
 * says something. */
export const isBetter = (one, other, now) =>
  isSilent(one, now) === isSilent(other, now) ? one.order > other.order : isSilent(other, now);

/** One line has a whole /64 of IPv6 addresses, so they count as one. */
export function senderOf(ip) {
  if (!ip.includes(":")) return ip;
  const [head, tail] = ip.split("::");
  const groups = head.split(":").filter(Boolean);
  const after = tail === undefined ? [] : tail.split(":").filter(Boolean);
  while (tail !== undefined && groups.length + after.length < 8) groups.push("0");
  return [...groups, ...after].slice(0, 4).map((group) => Number.parseInt(group, 16).toString(16)).join(":");
}

const BYTES_PER_SEC = 1024 * 1024;
const BURST = 4 * BYTES_PER_SEC;
const TELL_EVERY_MS = 5_000;
/** A small message costs as much as a larger one. */
const LEAST_BYTES = 512;

/** How fast one connection may send. */
export class Pace {
  constructor(now) {
    this.left = BURST;
    this.at = now;
    this.told = 0;
  }

  take(length, now) {
    const bytes = Math.max(length, LEAST_BYTES);
    this.left = Math.min(BURST, this.left + ((now - this.at) / 1000) * BYTES_PER_SEC);
    this.at = now;
    if (this.left < bytes) return false;
    this.left -= bytes;
    return true;
  }

  tell() {
    if (this.at - this.told < TELL_EVERY_MS) return false;
    this.told = this.at;
    return true;
  }
}

const isHost = (about) => isSame(about.id, about.host);

/** Whether one is the computer of the other. Two devices of a computer do not even hear about each other. */
export const belongTogether = (one, other) => isSame(one.host, other.host) && isHost(one) !== isHost(other);
