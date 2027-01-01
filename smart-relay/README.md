# The relay of Smart Connect

It passes encrypted datagrams between a computer with CresoEdit and the devices this computer let in, when they are in
different networks and no straight connection works. It speaks the relay protocol of [iroh](https://www.iroh.computer/) 1.x, as
far as Smart Connect needs it. [docs/smart-connect.md](../docs/smart-connect.md) says how CresoEdit uses it.

It is a Cloudflare Worker at `relay.creso.dev`, with one Durable Object for each computer. Released apps know this address
(`SMART_RELAY` in `creso-core`), so it stays, and so do the tickets and the protocol they use.

## Who may use it

Everybody, without an account. A connection needs a ticket that a computer signed with its key:

- An invitation has one that works for a few minutes. A paired device gets one of its own that lasts half a year and is renewed
  while it is connected. Without a valid ticket the answer is `401`.
- A ticket opens only the object of the computer that signed it. There a device reaches that computer and nobody
  else. Two devices never reach each other.
- A device that was revoked is refused by the computer itself. Its ticket may still open a connection to the relay until
  it ends, but nobody answers there, and it can use up only one of the places and its own share of the day.
- Two programs with the same key are both let in, for example after a copy of the state folder, or while the chat manager
  asks a computer something that the editor is connected to. The newer one gets what is sent to the key, and the older one
  waits until that one is gone, as in the relay of iroh. Ending it does not help: it comes back at once, and both
  would throw each other out for ever.

## Limits

| Limit | Value |
|---|---|
| Connections at the same time | The computer and 15 devices, 4 of them still pairing. The computer and each device can have up to 4 |
| Messages | 200,000 a day for each computer with its devices, 80,000 of them from one device |
| Data | 1 GiB a day for each computer with its devices, 256 MiB of it from one device, and 1 MiB/s with 4 MiB at once for each connection |
| New connections | 60 a minute from one IP address (IPv6: from one /64) |

A day ends at midnight UTC.

**They do not stop an attacker.** Anybody can make keys and play many computers, and about ten of them use up what the account
has in a day. The relay then refuses everybody until midnight UTC, and nothing costs money. Whoever needs more
runs a relay of their own.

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

So about 300 computers can be connected all day **while no device is connected to them**. One that is needs more. This is
what both sides together needed on one machine, with the relay in the runtime of Workers (January 2027):

| Connected to a computer | Messages an hour | Requests an hour | What a day is enough for |
|---|---|---|---|
| Another computer, straight; the relay is only there in case | 1,100 | 55 | 75 pairs all day |
| Another computer through the relay, and nobody does anything | 2,800 | 140 | 30 pairs all day |
| Another computer through the relay, and an agent writes | 50,000 | 2,500 | 40 hours for all together |
| A phone through the relay that shows what an agent writes | 71,000 | 3,600 | 28 hours for all together |

iroh sends something every 5 seconds to see that the other side is still there, and does not allow longer pauses. What an
agent writes leaves for another computer in steps of 300 ms when it goes through a relay (`outlet.rs` in `creso-remote`):
word by word, it was up to 370,000 messages an hour. A phone gets something every 200 ms at most.

When the requests to Durable Objects are used up, the relay refuses everybody until midnight UTC; straight connections go
on. When the requests to Workers are used up, the push server does not work until then either. A computer that gets an
error waits 1, 5, 15, and then 60 minutes before it tries again. Look at the requests in the Cloudflare dashboard after a
release.

## What it sees

| It gets | What happens to it |
|---|---|
| Encrypted datagrams | Passed on. Only the two devices have the keys |
| The IDs (public keys) of the computers and devices, and their tickets | In memory, while they are connected. The IDs are also stored with how much was sent, see below |
| Their IP addresses, when they are connected, and how much they send | The address is a name for the limit of new connections for a minute. Cloudflare sees it, too |

It stores only the number of messages and bytes of the day, for each computer and for each of its devices, and deletes them
after midnight UTC. Cloudflare can bring back what an object stored in the last 30 days. It logs nothing, and logging at
Cloudflare is off (`observability` in `wrangler.toml`). Cloudflare counts requests for its statistics. Do not run
`wrangler tail`: it shows the addresses of users. The [privacy policy](https://edit.creso.dev/legal/privacy/) says the same:
change both.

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

To run a relay of your own, follow [A relay of your own](../docs/user/own-relay.md).

## Close it

In an emergency, for example when it is abused or the push server gets no requests any more:

```bash
npm run remove
```

It deletes the Worker with everything it stores, and its address. Requests then do not reach the account any more, which a
Worker that refuses them could not do. Straight connections go on, and `npm run deploy` opens it again.

## Work on it

```bash
npm ci
npm test            # limits, tickets, and the protocol; needs no packages
npm run test:app    # starts it with wrangler on this computer and connects two real iroh clients through it
```

Both run on this computer only and need no account. They show that the code works, **not** that it does at Cloudflare: free
plan, sleeping, and updates of their network behave differently there. Say in a report which of the two you mean.
