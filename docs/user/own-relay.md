# A relay of your own

**You do not need this.** Leave **Settings → Remote → Smart Connect → Your own relay** empty, and CresoEdit uses its own relay, `relay.creso.dev`. It is free and needs no account.

## What a relay is

With [Smart Connect](remote-companion.md#smart-connect-beta), your devices try to connect straight to each other. Many networks do not allow that, for example mobile data. Then both sides connect to a small server on the internet, the relay, and it passes the encrypted data on. No relay can read your data, neither ours nor yours.

A relay of your own makes sense in two cases:

- You do not want our server to see the IP addresses of your devices, when they are connected, and how much they send.
- You want the daily limit for yourself. Everybody shares the one of our relay.

## What you need

- An account at [Cloudflare](https://dash.cloudflare.com/sign-up). The free plan is enough and costs nothing: when its limit for the day is used up, the relay pauses until midnight UTC.
- [Node.js](https://nodejs.org) 22 or newer, and Git.

You need no server and no domain.

## Set it up

1. Get the files of the relay:

   ```bash
   git clone --depth 1 https://github.com/cresohq/cresoedit
   cd cresoedit/smart-relay
   npm ci
   ```

2. Open `wrangler.toml` in this folder and choose the address:
   - **Without a domain of your own:** change `workers_dev = false` to `workers_dev = true` and delete the line that starts with `routes =`.
   - **With a domain that is in your Cloudflare account:** replace `relay.creso.dev` in the line `routes =` with your address, for example `relay.example.com`.

3. Sign in and upload it:

   ```bash
   npx wrangler login
   npm run deploy
   ```

   The end of the output shows the address, for example `https://cresoedit-smart-relay.your-name.workers.dev`. When Cloudflare asks for a `workers.dev` name first, choose any.

4. Open the address with `/ping` at the end in your browser. An empty page without an error means that the relay runs. A new address can take a few minutes.

5. In CresoEdit, enter the address without `/ping` under **Settings → Remote → Smart Connect → Your own relay** and click **Apply**. The line below then says that the relay is connected. Do this on each of your computers.

6. Pair your devices once more: **Pair Device**, and scan the new QR code. They learn the address of the relay from it. You do not have to revoke them first.

## Update, change, or remove it

- **Update:** `git stash`, `git pull`, and `git stash pop` in the folder keep your address. Then run `npm ci` and `npm run deploy` again. This is only needed when the changelog of CresoEdit says so.
- **Go back to our relay:** empty the field, click **Apply**, and pair your devices once more.
- **Remove it:** `npm run remove` in the folder deletes the relay at Cloudflare.

Limits, and what the relay stores, are in the [README of the relay](https://github.com/cresohq/cresoedit/blob/main/smart-relay/README.md).
