// Apple takes messages for the iPhone with a token signed by the key of the developer account.

import { fromBase64, signedToken, signingKey } from './bytes.js';
import { post } from './http2.js';
import { BUSY, FAILED, GONE, SENT } from './server.js';

const APPS = {
  iphone: { host: 'api.push.apple.com', topic: 'dev.creso.edit' },
  iphone_debug: { host: 'api.sandbox.push.apple.com', topic: 'dev.creso.edit.debug' },
};
const KEEP_SECS = 12 * 60 * 60;
/** Apple refuses tokens older than an hour, and new ones more often than every 20 minutes. */
const TOKEN_SECS = 45 * 60;
/** What the phone shows when it cannot decrypt the message. The sender has no say in it. */
const NEWS = { title: 'CresoEdit', body: 'CresoEdit has news.' };
/** The address belongs to a phone without the app, or to another app. */
const GONE_REASONS = ['BadDeviceToken', 'DeviceTokenNotForTopic', 'ExpiredToken', 'Unregistered'];

export async function sendToApple({ to, address, tag, message }, env, connect) {
  const { host, topic } = APPS[to];
  const answer = await post(connect, host, `/3/device/${address}`, {
    authorization: `bearer ${await appleToken(env)}`,
    'apns-topic': topic,
    'apns-push-type': 'alert',
    'apns-priority': '10',
    'apns-expiration': String(Math.floor(Date.now() / 1000) + KEEP_SECS),
    'apns-collapse-id': tag,
  }, JSON.stringify({ aps: { alert: NEWS, sound: 'default', 'mutable-content': 1 }, m: message }));
  if (answer.status === 200) return SENT;
  const reason = reasonIn(answer.body);
  if (answer.status === 410 || GONE_REASONS.includes(reason)) return GONE;
  if (reason === 'TooManyRequests') return BUSY;
  // The next message gets a new token.
  if (reason === 'ExpiredProviderToken') await env.TOKENS.delete(tokenName(env));
  console.error('apple', answer.status, reason);
  return FAILED;
}

function reasonIn(body) {
  try {
    const { reason } = JSON.parse(body);
    return /^[A-Za-z]{1,40}$/.test(reason) ? reason : 'unknown';
  } catch {
    return 'unknown';
  }
}

const tokenName = (env) => `apple:${env.APPLE_KEY_ID}`;

/** All copies of the server share one token. */
async function appleToken(env) {
  const name = tokenName(env);
  const kept = await env.TOKENS.get(name);
  if (kept) return kept;
  const pem = env.APPLE_KEY.replace(/-----[A-Z ]+-----/g, '').replace(/\s/g, '');
  const key = await signingKey(fromBase64(pem));
  const claims = { iss: env.APPLE_TEAM_ID, iat: Math.floor(Date.now() / 1000) };
  const token = await signedToken(key, { kid: env.APPLE_KEY_ID }, claims);
  await env.TOKENS.put(name, token, { expirationTtl: TOKEN_SECS });
  return token;
}
