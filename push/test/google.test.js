import assert from 'node:assert/strict';
import { generateKeyPairSync, verify } from 'node:crypto';
import { mock, test } from 'node:test';
import { googleKey, sendToGoogle } from '../src/google.js';
import { ANDROID, message } from './samples.js';

const { privateKey, publicKey } = generateKeyPairSync('ec', { namedCurve: 'P-256' });
const env = { GOOGLE_KEY: JSON.stringify(privateKey.export({ format: 'jwk' })) };

test('signs the request with the key phones register with', async () => {
  let sent;
  const outcome = await sendToGoogle(message(), env, async (url, init) => {
    sent = { url, ...init };
    return new Response(null, { status: 201 });
  });
  assert.equal(outcome, 'sent');
  assert.equal(sent.url, `https://fcm.googleapis.com/fcm/send/${ANDROID}`);
  assert.equal(sent.body, message().message);
  const [, token, key] = /^vapid t=(\S+), k=(\S+)$/.exec(sent.headers.authorization);
  assert.equal(key, googleKey(env));
  assert.equal(Buffer.from(key, 'base64url').length, 65);
  const [header, claims, signature] = token.split('.');
  const signed = Buffer.from(`${header}.${claims}`);
  const how = { key: publicKey, dsaEncoding: 'ieee-p1363' };
  assert.ok(verify('sha256', signed, how, Buffer.from(signature, 'base64url')));
  const { aud, exp } = JSON.parse(Buffer.from(claims, 'base64url'));
  assert.equal(aud, 'https://fcm.googleapis.com');
  assert.ok(exp > Date.now() / 1000 && exp < Date.now() / 1000 + 24 * 60 * 60);
});

test('understands the answers of Google', async () => {
  const log = mock.method(console, 'error', () => {});
  const outcomes = { 200: 'sent', 201: 'sent', 400: 'failed', 403: 'gone', 404: 'gone', 410: 'gone', 429: 'busy', 500: 'failed' };
  for (const [status, outcome] of Object.entries(outcomes)) {
    const answer = async () => new Response('about APA91b', { status: Number(status) });
    assert.equal(await sendToGoogle(message(), env, answer), outcome, status);
  }
  assert.ok(!JSON.stringify(log.mock.calls.map((call) => call.arguments)).includes('APA91b'));
  log.mock.restore();
});
