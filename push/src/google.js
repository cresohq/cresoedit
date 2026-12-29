// Google takes messages for Android as Web Push, which needs a key pair and no account (RFC 8292).

import { base64url, fromBase64, signedToken, signingKey } from './bytes.js';
import { BUSY, FAILED, GONE, SENT } from './server.js';

const GOOGLE = 'https://fcm.googleapis.com';
const CONTACT = 'https://edit.creso.dev';
/** An older message says nothing the user still needs. */
const KEEP_SECS = 12 * 60 * 60;
const TOKEN_SECS = 60 * 60;

/** The public half of the key, as phones register with it. */
export function googleKey(env) {
  const { x, y } = JSON.parse(env.GOOGLE_KEY);
  return base64url([4, ...fromBase64(x), ...fromBase64(y)]);
}

export async function sendToGoogle({ address, message }, env, fetch) {
  const { kty, crv, x, y, d } = JSON.parse(env.GOOGLE_KEY);
  const key = await signingKey({ kty, crv, x, y, d });
  const claims = { aud: GOOGLE, exp: Math.floor(Date.now() / 1000) + TOKEN_SECS, sub: CONTACT };
  const token = await signedToken(key, { typ: 'JWT' }, claims);
  const answer = await fetch(`${GOOGLE}/fcm/send/${address}`, {
    method: 'POST',
    redirect: 'manual',
    headers: {
      authorization: `vapid t=${token}, k=${googleKey(env)}`,
      'content-type': 'application/octet-stream',
      'content-encoding': 'aes128gcm',
      ttl: String(KEEP_SECS),
      urgency: 'high',
    },
    body: message,
  });
  await answer.body?.cancel();
  if (answer.ok) return SENT;
  // 403: registered with a key that was replaced since. The phone has to register again.
  if ([403, 404, 410].includes(answer.status)) return GONE;
  if (answer.status === 429) return BUSY;
  console.error('google', answer.status);
  return FAILED;
}
