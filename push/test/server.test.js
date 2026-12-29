import assert from 'node:assert/strict';
import { mock, test } from 'node:test';
import { handle } from '../src/server.js';
import { ANDROID, IPHONE, message } from './samples.js';

function limit(most) {
  const used = new Map();
  return {
    names: used,
    async limit({ key }) {
      used.set(key, (used.get(key) ?? 0) + 1);
      return { success: used.get(key) <= most };
    },
  };
}

function services(changes = {}) {
  const passed = [];
  const pass = async (one) => {
    passed.push(one);
    return 'sent';
  };
  return {
    passed, perPhone: limit(2), perSender: limit(5), googleKey: () => 'public', toGoogle: pass, toApple: pass, ...changes,
  };
}

function post(body, { path = '/v1/messages', headers = {}, method = 'POST' } = {}) {
  return new Request(`https://push.example${path}`, {
    method,
    headers: { 'cf-connecting-ip': '192.0.2.1', ...headers },
    body: typeof body === 'string' ? body : JSON.stringify(body),
  });
}

test('passes a message on to its system', async () => {
  const google = services({ toApple: assert.fail });
  assert.equal((await handle(post(message()), google)).status, 204);
  assert.deepEqual(google.passed, [message()]);
  const forIphone = message({ to: 'iphone', address: IPHONE });
  const apple = services({ toGoogle: assert.fail });
  assert.equal((await handle(post(forIphone), apple)).status, 204);
  assert.deepEqual(apple.passed, [forIphone]);
});

test('limits what one phone gets', async () => {
  const all = services();
  const answers = [];
  for (let sent = 0; sent < 3; sent += 1) answers.push(await handle(post(message()), all));
  assert.deepEqual(answers.map((answer) => answer.status), [204, 204, 429]);
  assert.equal(answers[2].headers.get('retry-after'), '60');
  const other = message({ address: `${ANDROID.slice(0, -1)}y` });
  assert.equal((await handle(post(other), all)).status, 204);
  assert.ok(![...all.perPhone.names.keys()].some((name) => name.includes(ANDROID)), 'the limit gets no address');
});

test('limits what one sender sends, also when it is nonsense', async () => {
  const all = services();
  for (let sent = 0; sent < 5; sent += 1) assert.equal((await handle(post('nonsense'), all)).status, 400);
  assert.equal((await handle(post(message()), all)).status, 429);
  assert.equal((await handle(post(message(), { headers: { 'cf-connecting-ip': '192.0.2.2' } }), all)).status, 204);
});

test('refuses large requests, also without a size', async () => {
  const large = 'x'.repeat(5000);
  assert.equal((await handle(post(large), services())).status, 413);
  const stream = new Request('https://push.example/v1/messages', {
    method: 'POST', body: new Blob([large]).stream(), duplex: 'half',
  });
  assert.equal((await handle(stream, services())).status, 413);
});

test('has no other addresses', async () => {
  const get = (path) => handle(new Request(`https://push.example${path}`), services());
  assert.equal((await get('/')).status, 404);
  assert.equal((await get('/v1/messages')).status, 405);
  assert.equal((await get('/v1/key?for=me')).status, 404);
  assert.equal((await handle(post(message(), { path: '/v1/key' }), services())).status, 405);
  assert.deepEqual(await (await get('/v1/key')).json(), { google: 'public' });
});

test('says what became of the message', async () => {
  const outcomes = { sent: 204, gone: 410, busy: 429, failed: 503 };
  for (const [outcome, status] of Object.entries(outcomes)) {
    assert.equal((await handle(post(message()), services({ toGoogle: async () => outcome }))).status, status, outcome);
  }
});

test('a failure names no address, neither in the answer nor in the log', async () => {
  const log = mock.method(console, 'error', () => {});
  const broken = services({
    toGoogle: () => { throw new Error(`cannot reach ${ANDROID}`); },
    googleKey: () => { throw new Error('no key'); },
  });
  const answer = await handle(post(message()), broken);
  assert.equal(answer.status, 503);
  assert.ok(!(await answer.text()).includes(ANDROID));
  assert.equal((await handle(new Request('https://push.example/v1/key'), broken)).status, 503);
  assert.ok(log.mock.callCount() > 0);
  assert.ok(!JSON.stringify(log.mock.calls.map((call) => call.arguments)).includes('APA91b'));
  log.mock.restore();
});
