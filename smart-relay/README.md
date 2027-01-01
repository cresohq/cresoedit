# The private relay for testing Smart Connect

A relay for a test of at most one week. It passes encrypted datagrams between computers with CresoEdit and the devices
they let in, when these are in different networks and no straight connection works. It speaks the relay protocol of
[iroh](https://www.iroh.computer/) 1.x, as far as Smart Connect needs it. [docs/smart-connect.md](../docs/smart-connect.md)
says how the test builds use it.

It is a Cloudflare Worker with one Durable Object. It has no code, name, address, or key in common with the website or
the [push server](../push/README.md). **Only the maintainer deploys it.** No agent and no workflow does, and no public build
knows its address.

## Who may use it

- `npm run deploy` names the computers it serves, by their ID (**Settings → Remote → Smart Connect → Copy Computer ID**).
  The ID is a public key and no secret.
- Everyone else needs a ticket that one of these computers signed. An invitation has one that works for a few minutes, a
  paired device gets one of its own that lasts two weeks and is renewed while it is connected. Without a valid ticket
  the answer is `401`, before the request reaches the Durable Object.
- A device reaches only the computer that signed its ticket. Two devices never reach each other.
- A device that was revoked is refused by the computer itself. Its ticket may still open a connection to the relay until
  it ends, but nobody answers there.

## Limits

| Limit | Value |
|---|---|
| Runs for | At most 7 days after the deployment. Then it answers `410` and closes what is open |
| Computers | 8 |
| Connections at the same time | 24 |
| Messages | 600,000 a day |
| Data | 2 GiB a day, and 1 MiB/s with 4 MiB at once for each connection |

Without the three values that `npm run deploy` sets, it answers `410` to everything. So a deployment by mistake serves
nobody.

### The account has limits too

The relay is made for the **free plan** of Cloudflare Workers, where nothing can cost money: Cloudflare refuses what is
over the limit. Do not move it to a paid plan. These limits are for the whole account (as of December 2026,
[Workers](https://developers.cloudflare.com/workers/platform/limits/) and
[Durable Objects](https://developers.cloudflare.com/durable-objects/platform/pricing/)):

| A day | Free | What the relay needs |
|---|---|---|
| Requests | 100,000 | About 1,800 for each connected device that does nothing: one request a minute, and a ping every 15 seconds. Measured on a local relay for one minute, not at Cloudflare |
| Messages from devices | 20 count as one request | At most 30,000 requests, because of the limit above |
| Duration of Durable Objects | 13,000 GB-s | It sleeps while nothing is sent |

**The push server of the phone app is in the same account and shares the 100,000 requests.** When they are used up, phones
get no notifications until midnight UTC. So name only the computers that take part, look at the requests in the Cloudflare
dashboard once a day, and [take the relay down](#take-it-down) when it needs more than half of them. A computer that
gets an error from the relay waits 1, 5, 15, and then 60 minutes before it tries again, so a used-up limit
does not cause more requests.

## What it sees

| It gets | What happens to it |
|---|---|
| Encrypted datagrams | Passed on. Only the two devices have the keys |
| The IDs (public keys) of the computers and devices, and their tickets | In memory, while they are connected |
| Their IP addresses, when they are connected, and how much they send | Cloudflare sees them, the Worker does not look at the addresses |

It stores only the number of messages and bytes of the day. It logs nothing, and logging at Cloudflare is off
(`observability` in `wrangler.toml`). Cloudflare counts requests for its statistics. Do not run `wrangler tail` during a
test with others: it shows their addresses.

## Deploy it

By the owner of the account, with Node 22 or newer.

1. In this folder: `npm ci`, then `npx wrangler login`.
2. Look at the account: it has to be on the free plan, and the requests of the last days show how much is left.
3. Get the ID of each computer that takes part (see [Who may use it](#who-may-use-it)).
4. Deploy, here for three days and two computers:

   ```bash
   npm run deploy -- 3 <ID of the first computer> <ID of the second computer>
   ```

   It runs the tests first and prints the address, `https://cresoedit-smart-relay-test.<account>.workers.dev`, and when the
   relay ends.
5. Check that it is there and refuses strangers:

   ```bash
   curl -o /dev/null -s -w '%{http_code}\n' https://cresoedit-smart-relay-test.<account>.workers.dev/ping    # 200
   curl -o /dev/null -s -w '%{http_code}\n' https://cresoedit-smart-relay-test.<account>.workers.dev/relay   # 426
   ```

6. Prove the connection with two real clients, before you try the app. The probe plays a computer and a device on
   your computer, and uses the relay only. The relay has to know its ID, so add it in step 4:

   ```bash
   cargo run -p creso-smart --example relay_probe -- id /tmp/relay-probe.key
   cargo run -p creso-smart --example relay_probe -- test /tmp/relay-probe.key https://cresoedit-smart-relay-test.<account>.workers.dev
   rm /tmp/relay-probe.key
   ```

7. Enter the address under **Settings → Remote → Smart Connect → Relay** on each computer.

Do not write the address into an issue, a pull request, or a file of this repository.

To change who may use it or how long it runs, deploy again with the new values. Open connections end and come back by
themselves.

## Take it down

```bash
npm run remove
```

It deletes the Worker with its Durable Object and what that stores. Do this also after the week is over: the relay refuses
everything then, but each request still counts. This is the way back in an emergency too: paired devices then use a
straight connection, or say that the computer cannot be reached. Nothing else of CresoEdit needs the relay.

Afterwards:

1. `curl …/ping` no longer answers `200`, and the Worker is gone from the dashboard.
2. Empty the field **Relay** on the computers, or turn Smart Connect off.
3. `npx wrangler logout`, when you logged in only for this.

## Work on it

```bash
npm ci
npm test            # limits, tickets, and the protocol; needs no packages
npm run test:app    # starts it with wrangler on this computer and connects two real iroh clients through it
```

Both run on this computer only and need no account. They show that the code works, **not** that it does at Cloudflare: free
plan, sleeping, and updates of their network behave differently there. Say in a report which of the two you mean.
