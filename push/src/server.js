// Decides which requests are accepted, and what the sender hears.

import { MOST_BYTES, readMessage } from './format.js';
import { sha256 } from './bytes.js';

/** What happened to a message. Google and Apple answer with one of these. */
export const SENT = 'sent';
/** The address is not in use any more: the sender has to forget it. */
export const GONE = 'gone';
/** Too many messages for this phone. */
export const BUSY = 'busy';
/** Google or Apple did not take it, or a key is missing. It may work later. */
export const FAILED = 'failed';

const ANSWERS = {
  [SENT]: () => new Response(null, { status: 204 }),
  [GONE]: () => problem(410, 'gone'),
  [BUSY]: () => problem(429, 'busy', { 'retry-after': '60' }),
  [FAILED]: () => problem(503, 'unavailable', { 'retry-after': '60' }),
};

/** `services`: the limits, and the ways to Google and Apple. */
export async function handle(request, services) {
  const { pathname, search } = new URL(request.url);
  if (search) return problem(404, 'unknown');
  if (pathname === '/v1/key') {
    if (request.method !== 'GET') return problem(405, 'method', { allow: 'GET' });
    return key(services);
  }
  if (pathname === '/v1/messages') {
    if (request.method !== 'POST') return problem(405, 'method', { allow: 'POST' });
    return send(request, services);
  }
  return problem(404, 'unknown');
}

/** The public key Android phones register with. */
async function key(services) {
  const google = await attempt(services.googleKey);
  if (!google) return ANSWERS[FAILED]();
  return Response.json({ google }, { headers: { 'cache-control': 'public, max-age=3600' } });
}

async function send(request, services) {
  // The IP address is only a name for the limit; nothing keeps it.
  const sender = request.headers.get('cf-connecting-ip') ?? 'unknown';
  if (!(await isAllowed(services.perSender, sender))) return ANSWERS[BUSY]();
  const body = await readAtMost(request, MOST_BYTES);
  if (body === null) return problem(413, 'size');
  const message = readMessage(body);
  if (!message) return problem(400, 'format');
  if (!(await isAllowed(services.perPhone, await sha256(message.address)))) return ANSWERS[BUSY]();
  const pass = message.to === 'android' ? services.toGoogle : services.toApple;
  return ANSWERS[(await attempt(() => pass(message))) ?? FAILED]();
}

async function isAllowed(limit, name) {
  return (await limit.limit({ key: name })).success;
}

/** Runs `work`; `null` when it throws. The log gets the kind of error only: a text could name an address. */
async function attempt(work) {
  try {
    return await work();
  } catch (error) {
    console.error('failed', error?.name);
    return null;
  }
}

async function readAtMost(request, most) {
  if (Number(request.headers.get('content-length')) > most) return null;
  const chunks = [];
  let size = 0;
  for await (const chunk of request.body ?? []) {
    size += chunk.length;
    if (size > most) return null;
    chunks.push(chunk);
  }
  return new TextDecoder().decode(await new Blob(chunks).arrayBuffer());
}

function problem(status, error, headers = {}) {
  return Response.json({ error }, { status, headers });
}
