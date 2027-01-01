# Smart Connect

Smart Connect lets paired devices reach a computer from another network, without a VPN or a reverse proxy. It is a **beta**,
part of every build, and off until the user turns it on. How to use it is in
[Remote Companion](user/remote-companion.md#smart-connect-beta).

## How it works

- Both sides use [iroh](https://www.iroh.computer/): QUIC between two devices that know each other by a public key. Each
  CresoEdit has a key of its own (`smart-connect/identity.key` in its state folder, readable only by the user), and each
  device gets one per paired computer.
- Inside of that encrypted line run the same requests as before: `/api/v1` for the phone, `/api/computer/v1/ws` for other
  computers, with the same pairing code, tokens, permissions, and revocation (`crates/creso-remote/src/server/smart.rs`).
  Before a device is paired, it reaches only the pairing.
- **The invitation** (`CRESO-CONNECT-1.…`) has the public key of the computer, its addresses, the relay, and the one-time
  code. The device proves that it talks to the owner of that key before it sends the code. So an invitation is as secret as
  the code: it works once and for two minutes.
  The QR code has it behind the `#` of the usual link (`build_pairing_qr_text`), so an app that does not know invitations reads
  the link.
- **Automatic connections** use it too. A device that was paired with an invitation may bring others along like one with a code.
  The ticket it carries to another computer then comes with an invitation of the same lifetime (a computer 7 days, a phone 10
  minutes), and while such a ticket is open, the computer lets an unknown device as far as the pairing.
- **The way** is chosen by iroh and can change at any time: straight in the same network, straight through the internet, or
  the relay. CresoEdit shows what is in use. It tries nothing else when a computer refuses a device or is another one
  than at pairing.
- **What an agent writes** goes to another computer at once on a straight connection, and in steps of 300 ms through a relay,
  which counts messages (`crates/creso-remote/src/server/computer/outlet.rs`).
- **The relay** is our own ([`smart-relay/`](../smart-relay/README.md)), at `https://relay.creso.dev` (`SMART_RELAY` in
  `creso-core`), or [the one in the settings](user/own-relay.md). The public relays of iroh, its DNS, and its discovery are turned off in
  `crates/creso-smart`.

### When a straight connection works

| Networks | Straight? |
|---|---|
| The same network | Yes |
| A VPN such as Tailscale between both | Yes, through the VPN |
| IPv6 on both sides, and the firewall lets answers in | Usually |
| The router of one side opens ports by itself (UPnP, NAT-PMP, PCP) | Usually |
| Only IPv4 behind routers that do not | No: relay |

A device learns its addresses from its own network cards and from the router. Finding out the public address behind a router
needs a server for UDP, which Cloudflare Workers cannot be, and we use no one else's. So more connections take the relay
than iroh could manage with one. A connection through the relay never counts as straight, in the app or in a report.

## Build it

**Desktop** and terminal: every build has it. `--no-default-features` leaves it out.

**Android:** `./scripts/build-android.sh` builds its native library first (`mobile/smart-connect/build.sh`), which needs the
Android NDK (`sdkmanager 'ndk;28.2.13676358'`) and Rust. Without them, a debug build has no Smart Connect, and a release build
fails.

**iPhone and iPad:** Gradle builds the same library (`mobile/smart-connect/build-ios.sh`) and links it into the app. It needs a
Mac with Xcode and Rust. iOS opens its connections itself and takes none from others, so the app speaks HTTP over the
library with an engine of its own (`api/StreamEngine.kt`). No port is opened on the phone for it.

## Try it with separate settings

A debug build has its own data (`cresoedit-dev`), but reads the settings of the installed CresoEdit. Give it folders of its
own, so nothing you set up there changes yours:

```bash
mkdir -p /tmp/smart/{config,data,state,cache}
export HOME=/tmp/smart XDG_CONFIG_HOME=/tmp/smart/config XDG_DATA_HOME=/tmp/smart/data \
       XDG_STATE_HOME=/tmp/smart/state XDG_CACHE_HOME=/tmp/smart/cache
target/debug/cresoedit
```

Use another **Server port** than the installed app when both have the Remote Companion on. Then turn Smart Connect on and pair
as the user documentation says. `cresocli remote` prints the invitation, too.

To try everything without Cloudflare, run the relay on your computer (`npx wrangler dev` in `smart-relay/`, with the
arguments that `test/app.js` shows) and enter its address as **Your own relay**. Such a test says nothing about Cloudflare.

## Check the way

The word next to the name of the computer is the way that is in use: in **All projects** on the desktop, and at the top of
the phone app. The tooltip, and the list of computers on the phone, explain it and name the relay.

**Only the relay:** the menu of the computer in **All projects** has **Use only the relay**, the list of computers on the
phone the same switch. It counts for this one computer until you turn it off. To prove that data takes the relay:

1. Turn it on. The label changes to **Relay**.
2. Ask an agent for a long answer, and stop the relay meanwhile (end your own `wrangler dev`, never the public one).
3. The answer stops. After about 30 seconds the connection counts as lost, and there is no other way.
4. Start the relay again. The chat continues, and the message was sent once.

## Turn it off and go back

- **One computer:** turn off **Use Smart Connect**. Its connection to the relay ends at once. Devices paired with an address work as
  before; devices paired with an invitation wait until it is on again, or are paired again with the address.
- **For everybody, in an emergency:** [close the relay](../smart-relay/README.md#close-it). Straight connections go on.

## What it costs

- **Off:** nothing. No connection, no timer, no lookup.
- **On, as the computer that is reached:** one connection to the relay. While nobody does anything, that is one small request a minute and a ping every 15 seconds.
- **On the phone:** a connection only while the app is open, and during a Live call.
- **With Localhost Only or a public URL** the relay is not used at all, and a computer that was added with an address, for example
  of Tailscale, is reached at exactly this address, without iroh.

When the relay cannot be reached, the computer tries for a minute and then waits 1, 5, 15, and 60 minutes, or until its network
changes.

## Problems

| What you see | What to do |
|---|---|
| "The relay does not answer" | `curl https://relay.creso.dev/ping` answers `200` while it runs. Otherwise the limit of the day is used up, for this computer or for all ([limits](../smart-relay/README.md#limits)) |
| The relay is connected, but the phone does not get through | The invitation is older than two minutes, or was used. Make a new one |
| `401` from the relay | The ticket is not valid: the clock of the computer is wrong |
| **Direct** or **Internet** is never shown | See [the table above](#when-a-straight-connection-works). A guest Wi-Fi often separates its devices |
| **Relay** on a Mac although both are in the same network | macOS blocks the local network for CresoEdit, sometimes although its switch is on: in **System Settings → Privacy & Security → Local Network**, turn CresoEdit off and on again, even if it is on. The log of macOS then says "Got local network blocked notification" |
| The label is **Address** | This computer was added with its address and keeps using it. To use Smart Connect, pair again with an invitation |
| There is no label | The computer is not connected |

The log has no addresses, keys, tickets, or codes of Smart Connect. Logs of iroh are off. `RUST_LOG=iroh=debug`
turns them on for your own search: they contain addresses and IDs, so do not share them.
