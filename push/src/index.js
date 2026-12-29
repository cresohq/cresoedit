// Passes encrypted messages from CresoEdit on to Google and Apple. It keeps nothing about them
// and cannot read them. README.md describes the requests.

import { connect } from 'cloudflare:sockets';
import { sendToApple } from './apple.js';
import { googleKey, sendToGoogle } from './google.js';
import { handle } from './server.js';

export default {
  fetch(request, env) {
    return handle(request, {
      perPhone: env.PER_PHONE,
      perSender: env.PER_SENDER,
      googleKey: () => googleKey(env),
      toGoogle: (message) => sendToGoogle(message, env, fetch),
      toApple: (message) => sendToApple(message, env, connect),
    });
  },
};
