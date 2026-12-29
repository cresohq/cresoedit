import assert from 'node:assert/strict';
import { generateKeyPairSync, verify } from 'node:crypto';
import http2 from 'node:http2';
import net from 'node:net';
import { Duplex } from 'node:stream';
import { after, before, beforeEach, mock, test } from 'node:test';
import { sendToApple } from '../src/apple.js';
import { post, statusIn } from '../src/http2.js';
import { IPHONE, message } from './samples.js';

const { privateKey, publicKey } = generateKeyPairSync('ec', { namedCurve: 'P-256' });

/** Stands in for Apple: Node's own HTTP/2, without TLS. */
const server = http2.createServer();
let answer;
let requests;
let asked;

/** `connect` of a Worker, but to the stand-in. */
function connect(address) {
  asked.push(address);
  const socket = net.connect(server.address().port, '127.0.0.1');
  const { readable, writable } = Duplex.toWeb(socket);
  const closed = new Promise((resolve) => socket.on('close', resolve));
  return { readable, writable, closed, close: async () => socket.destroy() };
}

function environment() {
  const tokens = new Map();
  return {
    tokens,
    APPLE_KEY: privateKey.export({ type: 'pkcs8', format: 'pem' }),
    APPLE_KEY_ID: 'KEY1234567',
    APPLE_TEAM_ID: 'TEAM123456',
    TOKENS: {
      get: async (name) => tokens.get(name) ?? null,
      put: async (name, value) => void tokens.set(name, value),
      delete: async (name) => void tokens.delete(name),
    },
  };
}

const forIphone = (changes) => message({ to: 'iphone', address: IPHONE, ...changes });

before(async () => {
  server.on('stream', (stream, headers) => {
    let body = '';
    stream.on('data', (chunk) => { body += chunk; });
    stream.on('error', () => {});
    stream.on('end', () => {
      requests.push({ headers, body });
      answer(stream);
    });
  });
  server.on('sessionError', () => {});
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
});
after(() => server.close());
beforeEach(() => {
  requests = [];
  asked = [];
  answer = (stream) => {
    stream.respond({ ':status': 200 });
    stream.end();
  };
});

const refuse = (status, reason) => (stream) => {
  stream.respond({ ':status': status, 'apns-id': 'x' });
  stream.end(JSON.stringify({ reason }));
};

test('sends the message and a text that the sender cannot choose', async () => {
  const env = environment();
  assert.equal(await sendToApple(forIphone(), env, connect), 'sent');
  assert.deepEqual(asked, [{ hostname: 'api.push.apple.com', port: 443 }]);
  const [{ headers, body }] = requests;
  assert.equal(headers[':path'], `/3/device/${IPHONE}`);
  assert.equal(headers['apns-topic'], 'dev.creso.edit');
  assert.equal(headers['apns-collapse-id'], message().tag);
  assert.deepEqual(JSON.parse(body), {
    aps: { alert: { title: 'CresoEdit', body: 'CresoEdit has news.' }, sound: 'default', 'mutable-content': 1 },
    m: message().message,
  });
  const [header, claims, signature] = headers.authorization.slice('bearer '.length).split('.');
  const how = { key: publicKey, dsaEncoding: 'ieee-p1363' };
  assert.ok(verify('sha256', Buffer.from(`${header}.${claims}`), how, Buffer.from(signature, 'base64url')));
  assert.equal(JSON.parse(Buffer.from(header, 'base64url')).kid, 'KEY1234567');
  assert.equal(JSON.parse(Buffer.from(claims, 'base64url')).iss, 'TEAM123456');
});

test('the longest message fits what Apple takes', async () => {
  const longest = forIphone({ message: 'A'.repeat(2768) });
  assert.equal(await sendToApple(longest, environment(), connect), 'sent');
  assert.ok(requests[0].body.length <= 4096);
});

test('debug apps have an address of their own', async () => {
  await sendToApple(forIphone({ to: 'iphone_debug' }), environment(), connect);
  assert.equal(asked[0].hostname, 'api.sandbox.push.apple.com');
  assert.equal(requests[0].headers['apns-topic'], 'dev.creso.edit.debug');
});

test('uses its token again until Apple says it is too old', async () => {
  const log = mock.method(console, 'error', () => {});
  const env = environment();
  await sendToApple(forIphone(), env, connect);
  await sendToApple(forIphone(), env, connect);
  assert.equal(requests[0].headers.authorization, requests[1].headers.authorization);
  answer = refuse(403, 'ExpiredProviderToken');
  assert.equal(await sendToApple(forIphone(), env, connect), 'failed');
  assert.equal(env.tokens.size, 0);
  log.mock.restore();
});

test('understands the answers of Apple', async () => {
  const log = mock.method(console, 'error', () => {});
  const cases = [
    [410, 'Unregistered', 'gone'],
    [400, 'BadDeviceToken', 'gone'],
    [400, 'DeviceTokenNotForTopic', 'gone'],
    [429, 'TooManyRequests', 'busy'],
    [429, 'TooManyProviderTokenUpdates', 'failed'],
    [403, 'InvalidProviderToken', 'failed'],
    [500, 'InternalServerError', 'failed'],
  ];
  for (const [status, reason, outcome] of cases) {
    answer = refuse(status, reason);
    assert.equal(await sendToApple(forIphone(), environment(), connect), outcome, reason);
  }
  assert.ok(!JSON.stringify(log.mock.calls.map((call) => call.arguments)).includes(IPHONE));
  log.mock.restore();
});

test('gives up when the connection breaks or nobody answers', async () => {
  answer = (stream) => stream.close(http2.constants.NGHTTP2_REFUSED_STREAM);
  await assert.rejects(post(connect, 'x', '/', {}, ''));
  answer = (stream) => stream.session.destroy();
  await assert.rejects(post(connect, 'x', '/', {}, ''));
  answer = () => {};
  await assert.rejects(post(connect, 'x', '/', {}, '', 50), /No answer in time/);
});

test('reads the status in all its forms', () => {
  const cases = {
    'known header': [[0x88], 200],
    'after a change of the table': [[0x3f, 0xe1, 0x1f, 0x88], 200],
    'plain text (as Apple sends it)': [[0x48, 3, 0x34, 0x30, 0x33], 403],
    'compressed 410': [[0x48, 0x82, 0b01101000, 0b00100000], 410],
    'compressed 429': [[0x08, 0x83, 0b01101000, 0b01001111, 0b11111111], 429],
  };
  for (const [name, [block, status]] of Object.entries(cases)) {
    assert.equal(statusIn(Uint8Array.from(block)), status, name);
  }
  assert.throws(() => statusIn(Uint8Array.from([0x40, 1, 0x61, 1, 0x62])));
});
