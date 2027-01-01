// Each computer has limits of its own, so that one cannot use up what the free plan gives all of them together: 100,000
// requests to objects a day, where 20 WebSocket messages count as one (README.md).

import { isSame } from "./bytes.js";

export const DAY_LIMITS = { messages: 200_000, bytes: 1024 * 1024 * 1024 };
const SAVE_EVERY = 500;

/** The traffic of one day (UTC, like the limits of Cloudflare). Loses at most a few hundred messages when it sleeps. */
export class Budget {
  constructor(storage) {
    this.storage = storage;
    this.used = storage.kv.get("used") ?? { day: 0, messages: 0, bytes: 0 };
    this.unsaved = 0;
  }

  turn(now) {
    const day = Math.floor(now / 86_400);
    if (this.used.day !== day) this.used = { day, messages: 0, bytes: 0 };
  }

  has(now) {
    this.turn(now);
    return this.used.messages < DAY_LIMITS.messages && this.used.bytes < DAY_LIMITS.bytes;
  }

  take(bytes, now) {
    if (!this.has(now)) {
      this.save();
      return false;
    }
    this.used.messages += 1;
    this.used.bytes += bytes;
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

const BYTES_PER_SEC = 1024 * 1024;
const BURST = 4 * BYTES_PER_SEC;
const TELL_EVERY_MS = 5_000;

/** How fast one connection may send. */
export class Pace {
  constructor(now) {
    this.left = BURST;
    this.at = now;
    this.told = 0;
  }

  take(bytes, now) {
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
