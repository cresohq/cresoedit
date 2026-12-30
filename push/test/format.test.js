import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { MOST_BYTES, readMessage } from '../src/format.js';
import { ANDROID, IPHONE, message } from './samples.js';

const read = (value) => readMessage(JSON.stringify(value));

test('accepts messages for every system', () => {
  assert.deepEqual(read(message()), message());
  for (const to of ['iphone', 'iphone_debug']) assert.ok(read(message({ to, address: IPHONE })), to);
});

test('accepts what CresoEdit encrypts', () => {
  const recorded = new URL('../../crates/creso-remote/tests/api-fixtures/push.json', import.meta.url);
  const encrypted = JSON.parse(readFileSync(recorded, 'utf8')).message;
  assert.ok(read(message({ message: encrypted })));
});

test('the longest message fits', () => {
  const longest = message({ message: 'A'.repeat(Math.ceil(((8 * 256 + 28) * 4) / 3)) });
  assert.ok(read(longest));
  assert.ok(JSON.stringify(longest).length < MOST_BYTES);
});

test('refuses everything else', () => {
  const cases = {
    'no JSON': 'hello',
    'a list': '[]',
    nothing: 'null',
    'a missing field': { ...message(), tag: undefined },
    'a field too many': { ...message(), title: 'Read me' },
    'another system': message({ to: 'web' }),
    'a name every object has': message({ to: 'constructor' }),
    'an address of the other system': message({ address: IPHONE }),
    'an address that leaves its path': message({ address: `${ANDROID.slice(0, -3)}/..` }),
    'an address elsewhere': message({ address: 'https://example.com/' }),
    'an address for Apple with a path': message({ to: 'iphone', address: `${'ab'.repeat(40)}/../x` }),
    'an address with a line break': message({ address: `${ANDROID}\n` }),
    'a readable message': message({ message: 'You won! Call now'.padEnd(379) }),
    'a size that is not filled up': message({ message: 'A'.repeat(380) }),
    'an empty message': message({ message: '' }),
    'a long message': message({ message: 'A'.repeat(3110) }),
    'a readable tag': message({ tag: 'Hello there, call me!!' }),
    'a number': message({ message: 5 }),
  };
  for (const [name, value] of Object.entries(cases)) {
    assert.equal(readMessage(typeof value === 'string' ? value : JSON.stringify(value)), null, name);
  }
});
