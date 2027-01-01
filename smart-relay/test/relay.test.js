import assert from "node:assert/strict";
import { test } from "node:test";

import { deriveKey } from "../src/blake3.js";
import { toHex } from "../src/bytes.js";
import {
  Budget,
  DAY_LIMITS,
  DEVICE_LIMITS,
  Pace,
  belongTogether,
  fitsIn,
  isBetter,
  isOver,
  isSilent,
  nameOf,
  senderOf,
} from "../src/limits.js";
import { canonicalUrl, forwardFrame, readAuth, readFrame } from "../src/protocol.js";
import { readTicket } from "../src/ticket.js";

const NOW = 1_800_000_000;
const DOMAIN = new TextEncoder().encode("cresoedit smart connect ticket v1\0");

async function newKey() {
  const pair = await crypto.subtle.generateKey({ name: "Ed25519" }, true, ["sign", "verify"]);
  const id = new Uint8Array(await crypto.subtle.exportKey("raw", pair.publicKey));
  const sign = async (message) => new Uint8Array(await crypto.subtle.sign("Ed25519", pair.privateKey, message));
  return { id, sign };
}

async function ticket(key, { device = new Uint8Array(32), expires = NOW + 60, version = 1 } = {}) {
  const signed = new Uint8Array(69);
  signed[0] = version;
  signed.set(key.id, 1);
  new DataView(signed.buffer).setUint32(33, expires);
  signed.set(device, 37);
  const signature = await key.sign(Buffer.concat([DOMAIN, signed]));
  return Buffer.concat([signed, signature]).toString("base64url");
}

// The official test vectors: input is 0, 1, 2, ... 250, 0, 1, ...
test("BLAKE3 derives the same keys as the reference", () => {
  const context = "BLAKE3 2019-12-27 16:29:52 test vectors context";
  const expected = {
    0: "2cc39783c223154fea8dfb7c1b1660f2ac2dcbd1c1de8277b0b0dd39b7e50d7d",
    1: "b3e2e340a117a499c6cf2398a19ee0d29cca2bb7404c73063382693bf66cb06c",
    1024: "7356cd7720d5b66b6d0697eb3177d9f8d73a4a5c5e968896eb6a689684302706",
  };
  for (const [length, key] of Object.entries(expected)) {
    const input = Uint8Array.from({ length: Number(length) }, (_, at) => at % 251);
    assert.equal(toHex(deriveKey(context, input)), key, length);
  }
  assert.throws(() => deriveKey(context, new Uint8Array(1025)), RangeError);
});

test("only a ticket its computer signed opens the relay", async () => {
  const [computer, stranger] = [await newKey(), await newKey()];
  const forAnyone = await ticket(computer);
  const read = await readTicket(forAnyone, NOW);
  assert.deepEqual([read.host, read.device], [computer.id, null]);
  const device = (await newKey()).id;
  assert.deepEqual((await readTicket(await ticket(computer, { device }), NOW)).device, device);
  const changed = Buffer.from(await ticket(computer, { device }), "base64url");
  changed[40] ^= 1;
  // A stranger says it comes from this computer.
  const forged = Buffer.from(await ticket(stranger), "base64url");
  forged.set(computer.id, 1);
  const refused = {
    expired: await ticket(computer, { expires: NOW }),
    "of a stranger": forged.toString("base64url"),
    "of another version": await ticket(computer, { version: 2 }),
    "changed later": changed.toString("base64url"),
    "cut off": forAnyone.slice(0, -4),
    "no base64": "%%%",
    empty: "",
  };
  for (const [what, text] of Object.entries(refused)) {
    assert.equal(await readTicket(text, NOW), null, what);
  }
});

test("a client proves its ID for this relay and this challenge only", async () => {
  const client = await newKey();
  const challenge = new Uint8Array(16).fill(7);
  const url = "https://relay.example.com/";
  const material = Buffer.concat([challenge, Buffer.from(url)]);
  const signature = await client.sign(deriveKey("iroh-relay handshake v3 challenge signature", material));
  const answer = new Uint8Array([1, ...client.id, 64, ...signature]);
  assert.deepEqual(await readAuth(answer, challenge, url), client.id);
  assert.equal(await readAuth(answer, challenge, "https://other.example.com/"), null);
  assert.equal(await readAuth(answer, new Uint8Array(16), url), null);
  assert.equal(await readAuth(answer.subarray(1), challenge, url), null);
});

test("the URL is the one iroh signs", () => {
  assert.equal(canonicalUrl("https://relay.example.com/relay"), "https://relay.example.com/");
  assert.equal(canonicalUrl("http://127.0.0.1:8799/relay"), "http://127.0.0.1:8799/");
});

test("frames are understood, and the sender is the one who proved it", () => {
  const to = new Uint8Array(32).fill(2);
  const from = new Uint8Array(32).fill(3);
  const one = new Uint8Array([4, ...to, 0, 9, 9]);
  const batch = new Uint8Array([5, ...to, 0, 0, 1, 9, 9]);
  assert.deepEqual(readFrame(one).to, to);
  assert.deepEqual([...forwardFrame(one, from)], [6, ...from, 0, 9, 9]);
  assert.deepEqual(readFrame(batch).to, to);
  assert.deepEqual([...forwardFrame(batch, from)], [7, ...from, 0, 0, 1, 9, 9]);
  const ping = new Uint8Array([9, 1, 2, 3, 4, 5, 6, 7, 8]);
  assert.deepEqual([...readFrame(ping).pong], [10, 1, 2, 3, 4, 5, 6, 7, 8]);
  for (const bytes of [[9], [4], [4, ...to, 0], [6, ...to, 0, 1], [1, ...to], [200]]) {
    assert.equal(readFrame(new Uint8Array(bytes)), null, String(bytes[0]));
  }
});

test("the traffic of a day and of a connection has an end", () => {
  const kept = new Map();
  const kv = { get: (name) => kept.get(name), put: (name, value) => kept.set(name, structuredClone(value)) };
  const alarms = [];
  const storage = { kv, setAlarm: (at) => alarms.push(at) };
  const budget = new Budget(storage);
  assert.ok(budget.take(DAY_LIMITS.bytes, NOW));
  assert.ok(!budget.take(1, NOW));
  budget.save();
  assert.ok(!new Budget(storage).has(NOW), "it forgets nothing when it wakes up");
  assert.ok(new Budget(storage).has(NOW + 86_400));
  for (let at = 0; at < 2; at += 1) {
    budget.take(1, NOW + 86_400);
    budget.save();
  }
  const midnight = (Math.floor(NOW / 86_400) + 1) * 86_400_000;
  assert.deepEqual(alarms, [midnight, midnight + 86_400_000], "one alarm a day cleans up");
  const pace = new Pace(0);
  assert.ok(pace.take(4 * 1024 * 1024, 0));
  assert.ok(!pace.take(1, 0));
  assert.ok(pace.take(1024 * 1024, 1000));
});

test("a device uses up its own share only", () => {
  const budget = new Budget({ kv: { get: () => undefined, put: () => {} }, setAlarm: () => {} });
  for (let sent = 0; sent < DEVICE_LIMITS.messages; sent += 1) assert.ok(budget.take(9, NOW, "phone"));
  assert.ok(!budget.take(9, NOW, "phone"));
  assert.ok(budget.take(9, NOW, "laptop"));
  assert.ok(budget.take(9, NOW, null), "the computer");
  assert.ok(budget.has(NOW + 86_400, "phone"), "the next day");
});

test("devices leave a place for their computer, and invitations for the devices", () => {
  const [desk, ...others] = Array.from({ length: 20 }, (_, at) => new Uint8Array(32).fill(at + 1));
  const own = { host: desk, device: desk };
  const device = (id) => ({ host: desk, device: id });
  const invited = { host: desk, device: null };
  assert.deepEqual([nameOf(own), nameOf(invited)], [null, "invited"]);
  const many = others.slice(0, 15).map(device);
  assert.ok(fitsIn(device(others[15]), [own, ...many.slice(1)]));
  assert.ok(!fitsIn(device(others[15]), many));
  assert.ok(fitsIn(own, many));
  const pairing = Array(4).fill(invited);
  assert.ok(!fitsIn(invited, pairing));
  assert.ok(fitsIn(device(others[0]), pairing));
  // One that was removed still has its ticket for months, and may not take the places of the others.
  const greedy = Array(4).fill(device(others[0]));
  assert.ok(!fitsIn(device(others[0]), greedy));
  assert.ok(fitsIn(device(others[0]), [...many.slice(1), greedy[0]]), "it has a place");
  assert.ok(fitsIn(device(others[15]), [...greedy, ...many.slice(1, 14)]), "it has only one");
  assert.ok(!fitsIn(invited, many), "pairing needs a place as well");
  assert.ok(!fitsIn(own, Array(4).fill(own)));
  assert.ok(isOver({ ...own, expires: NOW }, NOW));
  assert.ok(!isOver({ ...invited, expires: NOW }, NOW), "it is pairing");
  assert.ok(isOver({ ...invited, expires: NOW - 300 }, NOW));
});

test("of two connections with the same ID, the newer one counts while it says something", () => {
  const [older, newer] = [1, 2].map((order) => ({ order, seen: NOW }));
  const pick = (one, other, now) => [isBetter(one, other, now), isBetter(other, one, now)];
  assert.deepEqual(pick(newer, older, NOW), [true, false]);
  const later = NOW + 46;
  assert.ok(isSilent(newer, later) && !isSilent(newer, NOW + 45));
  assert.deepEqual(pick(newer, { ...older, seen: later }, later), [false, true], "the newer one is gone");
  assert.deepEqual(pick(newer, older, later), [true, false], "nobody else is there");
});

test("what is counted is stored soon, because the object sleeps without a word", () => {
  const stored = [];
  const storage = { kv: { get: () => undefined, put: (_, value) => stored.push(structuredClone(value)) }, setAlarm: () => {} };
  const budget = new Budget(storage);
  for (let sent = 0; sent < 250; sent += 1) budget.take(1, NOW, "phone");
  assert.deepEqual(stored.map((used) => [used.messages, used.devices.phone.messages]), [[100, 100], [200, 200]]);
});

test("all addresses of one IPv6 line count as one sender", () => {
  const line = senderOf("2001:db8:1:2::1");
  assert.equal(senderOf("2001:0db8:0001:0002:aaaa:bbbb:cccc:dddd"), line);
  assert.notEqual(senderOf("2001:db8:1:3::1"), line);
  assert.equal(senderOf("2001:db8::1"), "2001:db8:0:0");
  assert.equal(senderOf("192.0.2.1"), "192.0.2.1");
});

test("a device has to do with its computer only", () => {
  const [desk, other, phone, laptop] = [1, 2, 3, 4].map((byte) => new Uint8Array(32).fill(byte));
  const computer = { id: desk, host: desk };
  const device = { id: phone, host: desk };
  assert.ok(belongTogether(computer, device));
  assert.ok(belongTogether(device, computer));
  assert.ok(!belongTogether(device, { id: laptop, host: desk }), "another device of the same computer");
  assert.ok(!belongTogether(device, { id: other, host: other }), "another computer");
  assert.ok(!belongTogether(computer, { id: other, host: other }));
});
