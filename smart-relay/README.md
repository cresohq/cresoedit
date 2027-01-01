# The relay of Smart Connect

It passes encrypted datagrams between a computer with CresoEdit and the devices this computer let in, when they are in
different networks and no straight connection works. It speaks the relay protocol of [iroh](https://www.iroh.computer/) 1.x, as
far as Smart Connect needs it. [docs/smart-connect.md](../docs/smart-connect.md) says how CresoEdit uses it.

It is a Cloudflare Worker at `relay.creso.dev`, with one Durable Object for each computer. Released apps know this address
(`SMART_RELAY` in `creso-core`), so it stays, and so do the tickets and the protocol they use.

## Who may use it

Everybody, without an account. A connection needs a ticket that a computer signed with its key:

- An invitation has one that works for a few minutes. A paired device gets one of its own that lasts two weeks and is renewed
  while it is connected. Without a valid ticket the answer is `401`.
- A ticket opens only the object of the computer that signed it. There a device reaches that computer and nobody
  else. Two devices never reach each other.
- A device that was revoked is refused by the computer itself. Its ticket may still open a connection to the relay until
  it ends, but nobody answers there.

## Limits

| Limit | Value |
|---|---|
| Connections at the same time | 16 for each computer with its devices |
| Messages | 200,000 a day for each computer with its devices |
| Data | 1 GiB a day for each computer with its devices, and 1 MiB/s with 4 MiB at once for each connection |
| New connections | 60 a minute from one IP address |

A day ends at midnight UTC.

### The account has limits too

The relay is made for the **free plan** of Cloudflare Workers, where nothing can cost money: Cloudflare refuses what is
over the limit. The paid plan has no such end, so moving there needs a decision of the maintainer. These limits are for the
whole account (as of January 2027, [Workers](https://developers.cloudflare.com/workers/platform/limits/),
[static files](https://developers.cloudflare.com/workers/static-assets/billing-and-limitations/), and
[Durable Objects](https://developers.cloudflare.com/durable-objects/platform/pricing/)):

| A day | Free | What the relay needs |
|---|---|---|
| Requests to Workers | 100,000, **shared with the [push server](../push/README.md)** | One for each new connection. `/ping`, which each connected computer asks for about once a minute, is a file, and files are free |
| Requests to Durable Objects | 100,000 | One for each new connection, and one for 20 messages from devices. A connected computer that does nothing sends a ping every 15 seconds, which makes about 290 a day |
| Duration of Durable Objects | 13,000 GB-s | They sleep while nothing is sent |

So about 300 computers can be connected all day when none of them does anything, and fewer when they work. When the
requests to Durable Objects are used up, the relay refuses everybody until midnight UTC; straight connections go on. A computer
that gets an error waits 1, 5, 15, and then 60 minutes before it tries again. Look at the requests in the Cloudflare
dashboard after a release.

## What it sees

| It gets | What happens to it |
|---|---|
| Encrypted datagrams | Passed on. Only the two devices have the keys |
| The IDs (public keys) of the computers and devices, and their tickets | In memory, while they are connected |
| Their IP addresses, when they are connected, and how much they send | The address is a name for the limit of new connections for a minute. Cloudflare sees it, too |

It stores only the number of messages and bytes of the day for each computer, and deletes them after midnight UTC. It logs
nothing, and logging at Cloudflare is off (`observability` in `wrangler.toml`). Cloudflare counts requests for its
statistics. Do not run `wrangler tail`: it shows the addresses of users.

## Deploy it

By the owner of the account, with Node 22 or newer and the domain `creso.dev` in the Cloudflare account. An agent does it
only when the maintainer asks for it. Released apps use what is deployed: run both tests from [below](#work-on-it) first.

```bash
npm ci
npx wrangler login
npm run deploy
```

It runs the tests, creates the DNS entry of `relay.creso.dev` the first time, and ends open connections, which come back by
themselves. Then check it:

```bash
curl -o /dev/null -s -w '%{http_code}\n' https://relay.creso.dev/ping    # 200
curl -o /dev/null -s -w '%{http_code}\n' https://relay.creso.dev/relay   # 426
cargo run -p creso-smart --example relay_probe -- test /tmp/relay-probe.key https://relay.creso.dev
rm /tmp/relay-probe.key
```

The last one plays a computer and a device on your computer that use the relay only.

To run a relay of your own, change `name` and the address in `wrangler.toml`, deploy it in your account, and enter its address
under **Settings → Remote → Smart Connect → Your own relay**.

## Close it

In an emergency, for example when it is abused or the push server gets no requests any more:

```bash
npx wrangler deploy --var CLOSED:yes
```

It then answers `410` to everybody and closes what is open. Straight connections go on. `npm run deploy` opens it again.
`npm run remove` deletes the Worker with everything it stores; released apps then find no relay at all.

## Work on it

```bash
npm ci
npm test            # limits, tickets, and the protocol; needs no packages
npm run test:app    # starts it with wrangler on this computer and connects two real iroh clients through it
```

Both run on this computer only and need no account. They show that the code works, **not** that it does at Cloudflare: free
plan, sleeping, and updates of their network behave differently there. Say in a report which of the two you mean.
