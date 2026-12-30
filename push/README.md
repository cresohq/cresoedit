# The push server of the phone app

Hands encrypted notifications from CresoEdit to Google and Apple, which deliver them to phones whose app is closed.
Apple and Google accept messages only from someone who holds the key of the app, and that key must not be on
the computers of users. This server is that someone, and nothing more.

It is a Cloudflare Worker without dependencies, at `https://push.creso.dev`. CresoEdit calls it from
`crates/creso-remote/src/push/`; the app never does.

## What it sees

| It gets | What happens to it |
|---|---|
| The message, encrypted on the computer with a key only that computer and the phone have | Passed on. The server cannot read it, and its size is rounded up to 256 bytes |
| The push address of the phone | Passed on to Google or Apple. A hash of it is a name for the limit of the phone for a minute |
| A tag: a keyed hash that is the same for messages about the same chat, so that a newer one replaces the older | Passed on |
| The IP address of the computer, and the time | A name for the limit of the sender for a minute |

It stores no message, no address, and no list of users. The only thing it stores is the short-lived token it signs for
Apple. It logs only that a delivery failed: the status, Apple's reason, and the kind of the error, never an address.
Even that is visible only while somebody runs `npm run logs`. Cloudflare counts requests for its statistics.

## Requests

- `GET /v1/key` answers `{"google": "<public key>"}`. Android phones register with it at Google.
- `POST /v1/messages` takes `{"to": "android" | "iphone" | "iphone_debug", "address", "tag", "message"}` and nothing
  else. `iphone_debug` is the app that Xcode installs; Apple has a server of its own for it.

| Answer | Meaning |
|---|---|
| `204` | Google or Apple has it |
| `400`, `413` | Not this format, or too large |
| `410` | The phone has no such address any more: CresoEdit forgets it |
| `429` | Over the limit: 20 messages a minute for one phone, 60 from one IP address |
| `503` | Google or Apple did not take it, or a key is missing. CresoEdit tries a few times and then gives up |

The server connects to three fixed hosts only. An address with any character that could change where a request goes is
refused (`src/format.js`). A change of the format needs a new path (`/v2/`): installed versions of CresoEdit go on
using this one.

## Costs

It is made for the **free plan** of Cloudflare Workers, where nothing can cost money: after 100,000 requests in a day,
or 10 ms of computing time in one request, Cloudflare refuses it. The paid plan has no such end, so moving there
needs a decision of the maintainer, and first a `[limits]` with `cpu_ms = 10` in `wrangler.toml` and a budget alert.

## Set it up

Once, by the owner of the accounts. You need Node 22 or newer, the domain `creso.dev` in the Cloudflare account, and a
paid membership in the Apple Developer Program. All keys are secrets of the Worker. They are never in this
repository, in the app, in CresoEdit, or in CI.

1. In this folder: `npm ci`, then `npx wrangler login`.
2. Deploy: `npm run deploy`. It runs the tests first, creates the storage for the token, and connects the address. Until the
   keys are there, the server answers `503`.
3. Google. No account or project is needed: the server makes its own key.

   ```bash
   node new-google-key.js | npx wrangler secret put GOOGLE_KEY
   ```

4. Apple. In the [developer account](https://developer.apple.com/account/resources/authkeys/list), create a key with **Apple
   Push Notifications service (APNs)** for sandbox and production. Apple offers the file for download once.

   ```bash
   npx wrangler secret put APPLE_KEY < ~/Downloads/AuthKey_XXXXXXXXXX.p8
   npx wrangler secret put APPLE_KEY_ID     # the 10 characters in the name of the file
   npx wrangler secret put APPLE_TEAM_ID    # Membership details
   ```

   Keep the file in a password manager and delete the download.
5. Check: `curl https://push.creso.dev/v1/key` answers with a key.

Later changes need only `npm run deploy`.

## Replace a key

- **Apple:** create a second key, store it with its ID as in step 4, wait an hour, and revoke the old one. Nobody
  notices anything. When the old one leaked, revoke it at once: notifications for iPhones wait until the new one is there.
- **Google:** store a new one as in step 3. The old addresses of Android phones end with the old key. CresoEdit forgets
  each at the next message, and the phone gets a new one the next time its app connects. Until then it gets no
  notifications, so do this only when the key leaked.

## Work on it

```bash
npm ci
npm test
npm run dev    # http://localhost:8787, with keys from .dev.vars, which Git ignores
```

A debug build of CresoEdit uses another server on the same computer with
`CRESO_DEBUG_PUSH_SERVER=http://localhost:8787`. With a `GOOGLE_KEY` of your own, that is enough to get real notifications
in the Android emulator with Play Store. For the iPhone you need the key of your own Apple account and your own bundle ID
in `src/apple.js`.
