// One HTTP/2 request over a TCP socket. Apple speaks nothing else, and `fetch` of a Worker does
// not promise HTTP/2. Only what one small request and its answer need (RFC 9113, RFC 7541).

const PREFACE = 'PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n';
const DATA = 0;
const HEADERS = 1;
const RST_STREAM = 3;
const SETTINGS = 4;
const PING = 6;
const GOAWAY = 7;
const END_STREAM = 0x1;
const ACK = 0x1;
const END_HEADERS = 0x4;
const PADDED = 0x8;
const PRIORITY = 0x20;
/** A server may not send larger frames unless it is asked to. */
const MOST_FRAME = 16384;
const MOST_BODY = 4096;
const WAIT_MS = 10_000;

const text = new TextEncoder();

/** Sends `body` with POST and returns the status and the text of the answer. */
export async function post(connect, host, path, headers, body, waitMs = WAIT_MS) {
  const socket = connect({ hostname: host, port: 443 }, { secureTransport: 'on', allowHalfOpen: false });
  // Closing it early rejects this, which is no news.
  socket.closed.catch(() => {});
  let timer;
  const tooLate = new Promise((_, reject) => {
    timer = setTimeout(() => reject(new Error('No answer in time')), waitMs);
  });
  try {
    return await Promise.race([exchange(socket, host, path, headers, body), tooLate]);
  } finally {
    clearTimeout(timer);
    socket.close().catch(() => {});
  }
}

async function exchange(socket, host, path, headers, body) {
  const writer = socket.writable.getWriter();
  const fields = { ':method': 'POST', ':scheme': 'https', ':path': path, ':authority': host, ...headers };
  const block = Object.entries(fields).flatMap(([name, value]) => [0x10, ...string(name), ...string(value)]);
  await writer.write(joined([
    text.encode(PREFACE),
    // ENABLE_PUSH = 0
    frame(SETTINGS, 0, 0, [0, 2, 0, 0, 0, 0]),
    frame(HEADERS, END_HEADERS, 1, block),
    frame(DATA, END_STREAM, 1, text.encode(body)),
  ]));
  const answer = { status: 0, body: '' };
  for await (const { type, flags, stream, content } of frames(socket.readable)) {
    if (type === SETTINGS && !(flags & ACK)) await writer.write(frame(SETTINGS, ACK, 0, []));
    if (type === PING && !(flags & ACK)) await writer.write(frame(PING, ACK, 0, content));
    if (type === GOAWAY) throw new Error('The connection was refused');
    if (stream !== 1) continue;
    if (type === RST_STREAM) throw new Error('The request was refused');
    if (type === HEADERS && !answer.status) answer.status = statusIn(unpadded(content, flags));
    if (type === DATA) {
      answer.body += new TextDecoder().decode(unpadded(content, flags));
      if (answer.body.length > MOST_BODY) throw new Error('The answer is too long');
    }
    if ((type === HEADERS || type === DATA) && flags & END_STREAM) return answer;
  }
  throw new Error('The connection ended early');
}

function frame(type, flags, stream, content) {
  const size = content.length;
  return Uint8Array.from([size >> 16, (size >> 8) & 0xff, size & 0xff, type, flags, 0, 0, 0, stream, ...content]);
}

function joined(parts) {
  const all = new Uint8Array(parts.reduce((size, part) => size + part.length, 0));
  let at = 0;
  for (const part of parts) {
    all.set(part, at);
    at += part.length;
  }
  return all;
}

/** A string in a header block, not compressed. */
function string(value) {
  const bytes = text.encode(value);
  return [...number(bytes.length), ...bytes];
}

/** A number with a prefix of 7 bits. */
function number(value) {
  if (value < 127) return [value];
  const bytes = [127];
  let rest = value - 127;
  while (rest >= 128) {
    bytes.push((rest % 128) + 128);
    rest = Math.floor(rest / 128);
  }
  return [...bytes, rest];
}

async function* frames(readable) {
  let waiting = new Uint8Array(0);
  for await (const chunk of readable) {
    waiting = joined([waiting, new Uint8Array(chunk)]);
    while (waiting.length >= 9) {
      const size = (waiting[0] << 16) | (waiting[1] << 8) | waiting[2];
      if (size > MOST_FRAME) throw new Error('The frame is too long');
      if (waiting.length < 9 + size) break;
      const stream = ((waiting[5] & 0x7f) << 24) | (waiting[6] << 16) | (waiting[7] << 8) | waiting[8];
      yield { type: waiting[3], flags: waiting[4], stream, content: waiting.slice(9, 9 + size) };
      waiting = waiting.slice(9 + size);
    }
  }
}

function unpadded(content, flags) {
  const padding = flags & PADDED ? content[0] : 0;
  const start = (flags & PADDED ? 1 : 0) + (flags & PRIORITY ? 5 : 0);
  return content.slice(start, content.length - padding);
}

/** The digits in the compression of header values (RFC 7541, Appendix B): 5 bits, then 6. */
const SHORT_DIGITS = ['0', '1', '2'];
const FIRST_LONG_DIGIT = 0b011001;
/** `:status` in the list of known headers; these also have a value. */
const KNOWN_STATUS = { 8: 200, 9: 204, 10: 206, 11: 304, 12: 400, 13: 404, 14: 500 };

/** The status in a header block. It always comes first (RFC 9113, 8.3). */
export function statusIn(block) {
  let at = 0;
  // Changes of the size of the table.
  while ((block[at] & 0xe0) === 0x20) {
    if ((block[at] & 0x1f) === 0x1f) while (block[++at] & 0x80);
    at += 1;
  }
  const first = block[at];
  if (first & 0x80) return KNOWN_STATUS[first & 0x7f] ?? unknownStatus();
  // A value of its own for a known name: with, without, or never with an entry in the table.
  const name = (first & 0xc0) === 0x40 ? first & 0x3f : first & 0x0f;
  if (!(name in KNOWN_STATUS)) unknownStatus();
  const size = block[at + 1] & 0x7f;
  const value = block.slice(at + 2, at + 2 + size);
  const digits = block[at + 1] & 0x80 ? uncompressed(value) : new TextDecoder().decode(value);
  return /^[1-5][0-9]{2}$/.test(digits) ? Number(digits) : unknownStatus();
}

function uncompressed(bytes) {
  const bits = Array.from(bytes, (byte) => byte.toString(2).padStart(8, '0')).join('');
  let digits = '';
  for (let at = 0; digits.length < 3; ) {
    const short = SHORT_DIGITS[parseInt(bits.slice(at, at + 5), 2)];
    digits += short ?? String(parseInt(bits.slice(at, at + 6), 2) - FIRST_LONG_DIGIT + 3);
    at += short ? 5 : 6;
  }
  return digits;
}

function unknownStatus() {
  throw new Error('The answer has no status');
}
