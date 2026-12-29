// Prints a new key for Google, for `wrangler secret put GOOGLE_KEY`. It never touches the disk.
import { generateKeyPairSync } from 'node:crypto';

const { privateKey } = generateKeyPairSync('ec', { namedCurve: 'P-256' });
process.stdout.write(JSON.stringify(privateKey.export({ format: 'jwk' })));
