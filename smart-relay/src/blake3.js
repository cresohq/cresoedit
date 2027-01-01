// BLAKE3 for input of up to one chunk (1024 bytes), which is all the relay needs: iroh signs a key derived from
// the challenge, and the Worker runtime has no BLAKE3 of its own. Follows the reference in the BLAKE3 paper.

const IV = new Uint32Array([
  0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
]);
const ORDER = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];
const BLOCK = 64;
const CHUNK = 1024;

const CHUNK_START = 1;
const CHUNK_END = 2;
const ROOT = 8;
const DERIVE_KEY_CONTEXT = 32;
const DERIVE_KEY_MATERIAL = 64;

function mix(state, a, b, c, d, x, y) {
  const turn = (value, by) => (value >>> by) | (value << (32 - by));
  state[a] = state[a] + state[b] + x;
  state[d] = turn(state[d] ^ state[a], 16);
  state[c] = state[c] + state[d];
  state[b] = turn(state[b] ^ state[c], 12);
  state[a] = state[a] + state[b] + y;
  state[d] = turn(state[d] ^ state[a], 8);
  state[c] = state[c] + state[d];
  state[b] = turn(state[b] ^ state[c], 7);
}

function compress(chaining, block, length, flags) {
  const state = new Uint32Array(16);
  state.set(chaining);
  state.set(IV.subarray(0, 4), 8);
  state[14] = length;
  state[15] = flags;
  let words = block;
  for (let round = 0; round < 7; round += 1) {
    mix(state, 0, 4, 8, 12, words[0], words[1]);
    mix(state, 1, 5, 9, 13, words[2], words[3]);
    mix(state, 2, 6, 10, 14, words[4], words[5]);
    mix(state, 3, 7, 11, 15, words[6], words[7]);
    mix(state, 0, 5, 10, 15, words[8], words[9]);
    mix(state, 1, 6, 11, 12, words[10], words[11]);
    mix(state, 2, 7, 8, 13, words[12], words[13]);
    mix(state, 3, 4, 9, 14, words[14], words[15]);
    words = Uint32Array.from(ORDER, (from) => words[from]);
  }
  return Uint32Array.from({ length: 8 }, (_, at) => state[at] ^ state[at + 8]);
}

function hash(key, input, kind) {
  if (input.length > CHUNK) throw new RangeError("more than one chunk");
  const blocks = Math.max(1, Math.ceil(input.length / BLOCK));
  let chaining = key;
  for (let at = 0; at < blocks; at += 1) {
    const bytes = new Uint8Array(BLOCK);
    const part = input.subarray(at * BLOCK, (at + 1) * BLOCK);
    bytes.set(part);
    const view = new DataView(bytes.buffer);
    const words = Uint32Array.from({ length: 16 }, (_, word) => view.getUint32(word * 4, true));
    let flags = kind;
    if (at === 0) flags |= CHUNK_START;
    if (at === blocks - 1) flags |= CHUNK_END | ROOT;
    chaining = compress(chaining, words, part.length, flags);
  }
  return chaining;
}

/** `blake3::derive_key(context, material)`. */
export function deriveKey(context, material) {
  const key = hash(IV, new TextEncoder().encode(context), DERIVE_KEY_CONTEXT);
  const words = hash(key, material, DERIVE_KEY_MATERIAL);
  const out = new Uint8Array(32);
  const view = new DataView(out.buffer);
  words.forEach((word, at) => view.setUint32(at * 4, word, true));
  return out;
}
