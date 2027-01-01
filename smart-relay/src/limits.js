// Each computer has limits of its own, and so has each of its devices. They keep a broken or greedy client from using up
// what the free plan gives all of them together (README.md). Somebody who makes many keys on purpose gets past them.

import { isSame, toHex } from "./bytes.js";

export const DAY_LIMITS = { messages: 200_000, bytes: 1024 * 1024 * 1024 };
/** One device cannot take the relay away from its computer and the other devices. */
export const DEVICE_LIMITS = { messages: 50_000, bytes: 256 * 1024 * 1024 };
const SAVE_EVERY = 500;
const nothing = () => ({ messages: 0, bytes: 0 });
const isBelow = (used, limits) => used.messages < limits.messages && used.bytes < limits.bytes;

/** The traffic of one day (UTC, like the limits of Cloudflare). Loses at most a few hundred messages when it sleeps. */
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
const MOST_INVITED = 4;

/** Whether one more connection with this ticket fits in beside `others`. There is always a place for the computer. */
export function fitsIn(ticket, others) {
  const name = nameOf(ticket);
  if (name === null) return true;
  const names = others.map(nameOf).filter((other) => other !== null);
  if (name === "invited" && names.filter((other) => other === name).length >= MOST_INVITED) return false;
  return names.length < MOST_DEVICES;
}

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
