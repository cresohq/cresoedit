import assert from "node:assert/strict";
import { test } from "node:test";

import { deriveKey } from "../src/blake3.js";
import { fromHex, toHex } from "../src/bytes.js";
import { Budget, DAY_LIMITS, Pace, belongTogether } from "../src/limits.js";
import { canonicalUrl, forwardFrame, readAuth, readFrame } from "../src/protocol.js";
import { LONGEST_RUN_SECS, readSettings } from "../src/settings.js";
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

test("only a valid ticket of an allowed computer opens the relay", async () => {
  const [computer, stranger] = [await newKey(), await newKey()];
  const hosts = [computer.id];
  const forAnyone = await ticket(computer);
  assert.equal((await readTicket(forAnyone, hosts, NOW)).device, null);
  const device = (await newKey()).id;
  assert.deepEqual((await readTicket(await ticket(computer, { device }), hosts, NOW)).device, device);
  const changed = Buffer.from(await ticket(computer, { device }), "base64url");
  changed[40] ^= 1;
  const refused = {
    expired: await ticket(computer, { expires: NOW }),
    "of a stranger": await ticket(stranger),
    "of another version": await ticket(computer, { version: 2 }),
    "changed later": changed.toString("base64url"),
    "cut off": forAnyone.slice(0, -4),
    "no base64": "%%%",
    empty: "",
  };
  for (const [what, text] of Object.entries(refused)) {
    assert.equal(await readTicket(text, hosts, NOW), null, what);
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

test("without a right and short run the relay is closed", () => {
  const open = { HOSTS: "ab".repeat(32), DEPLOYED_AT: String(NOW), EXPIRES_AT: String(NOW + 60) };
  assert.deepEqual(readSettings(open, NOW), { hosts: [fromHex(open.HOSTS)], expires: NOW + 60 });
  const closed = {
    "nothing set": {},
    "no computer": { ...open, HOSTS: "" },
    "a wrong ID": { ...open, HOSTS: `${open.HOSTS},abc` },
    "no end": { ...open, EXPIRES_AT: undefined },
    "too long": { ...open, EXPIRES_AT: String(NOW + LONGEST_RUN_SECS + 1) },
    "a wrong end": { ...open, EXPIRES_AT: "soon" },
  };
  for (const [what, env] of Object.entries(closed)) assert.equal(readSettings(env, NOW), null, what);
  assert.equal(readSettings(open, NOW + 60), null, "the time is over");
});

test("the traffic of a day and of a connection has an end", () => {
  const kept = new Map();
  const storage = { get: (name) => kept.get(name), put: (name, value) => kept.set(name, structuredClone(value)) };
  const budget = new Budget(storage);
  assert.ok(budget.take(DAY_LIMITS.bytes, NOW));
  assert.ok(!budget.take(1, NOW));
  budget.save();
  assert.ok(!new Budget(storage).has(NOW), "it forgets nothing when it wakes up");
  assert.ok(new Budget(storage).has(NOW + 86_400));
  const pace = new Pace(0);
  assert.ok(pace.take(4 * 1024 * 1024, 0));
  assert.ok(!pace.take(1, 0));
  assert.ok(pace.take(1024 * 1024, 1000));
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
