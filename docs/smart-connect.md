# Smart Connect test builds

Smart Connect lets paired devices reach a computer from another network, without a VPN or a reverse proxy. It is a **test**:
only builds made with the steps below contain it. Public builds have neither the code nor the settings, and nothing here
is a promise for them. What testers see is in [Remote Companion](user/remote-companion.md#smart-connect-test-builds).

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
- **The way** is chosen by iroh and can change at any time: straight in the same network, straight through the internet, or
  the relay. CresoEdit shows what is in use. It tries nothing else when a computer refuses a device or is another one
  than at pairing.
- **The relay** is our own ([`smart-relay/`](../smart-relay/README.md)), for one test and at most a week. There is no other
  one: the public relays of iroh, its DNS, and its discovery are turned off in `crates/creso-smart`. Without a relay
  address, no connection leaves the computer.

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

**Desktop** and terminal, on Linux and macOS:

```bash
cargo build -p creso-app -p creso-cli --features creso-app/smart-connect,creso-cli/smart-connect
```

**Android debug app**, with its native library for phones and the emulator. Needs the Android NDK (`sdkmanager 'ndk;28.2.13676358'`)
and the Rust targets:

```bash
rustup target add aarch64-linux-android x86_64-linux-android
./mobile/smart-connect/build.sh
./scripts/build-android.sh debug
adb install -r target/android/CresoEdit-*-android-debug.apk
```

Without the first script the same app is built without Smart Connect. A release build never has it. The iPhone app has no Smart
Connect yet: its interface (`platform/SmartConnect.kt`) is there, and the app builds without it.

Never upload these builds or attach them to a release.

## Try it with separate settings

A debug build has its own data (`cresoedit-dev`), but reads the settings of the installed CresoEdit. Give it folders of its
own, so nothing you set up there changes yours:

```bash
mkdir -p /tmp/smart/{config,data,state,cache}
export HOME=/tmp/smart XDG_CONFIG_HOME=/tmp/smart/config XDG_DATA_HOME=/tmp/smart/data \
       XDG_STATE_HOME=/tmp/smart/state XDG_CACHE_HOME=/tmp/smart/cache
target/debug/cresoedit
```

Use another **Server port** than the installed app when both have the Remote Companion on. The Android debug app has its own
ID and keeps its computers apart from the released app.

1. **Settings → Remote:** turn on **Enable Remote Companion**. In new settings **Use Smart Connect** is on already, in existing ones
   you turn it on.
2. Under **Smart Connect (test)**, click **Copy Computer ID**. The maintainer adds it to the relay
   ([steps](../smart-relay/README.md#deploy-it)).
3. Enter the address of the relay and click **Apply**. The line below says when it is connected.
4. **Pair Device**, then scan the QR code with the phone, or **Copy Invitation** and paste it in the phone app or in
   **Connect to a Computer** on another computer. `cresocli remote` prints it, too.

To try everything without Cloudflare, run the relay on your computer: `npx wrangler dev` in `smart-relay/` with the values
that `test/app.js` shows. Only devices that reach that address can use it. Such a test says nothing about Cloudflare.

## Check the way

The word next to the name of the computer is the way that is in use: in **All projects** on the desktop, and at the top of
the phone app. The tooltip, and the list of computers on the phone, explain it and name the relay.

**Only the relay:** the menu of the computer in **All projects** has **Use only the relay (test)**, the list of computers on the
phone the same switch. It counts for this one computer until you turn it off. To prove that data takes the relay:

1. Turn it on. The label changes to **Relay**.
2. Ask an agent for a long answer, and stop the relay meanwhile (`npm run remove`, or end `wrangler dev`).
3. The answer stops. After about 30 seconds the connection counts as lost, and there is no other way.
4. Start the relay again. The chat continues, and the message was sent once.

## Turn it off and go back

- **One computer:** turn off **Use Smart Connect**. Its connection to the relay ends at once. Devices paired with an address work as
  before; devices paired with an invitation wait until it is on again, or are paired again with the address.
- **Remove it:** revoke the devices under **Paired devices**, uninstall the debug app, and delete the folders from above.
- **The relay:** [take it down](../smart-relay/README.md#take-it-down).

An installed CresoEdit that reads settings of a test build ignores `remote.smart_connect` and `remote.smart_connect_relay`.
A computer that was added with an invitation stays in its list and cannot be reached. Remove it there.

## What it costs

- **Off, or in a public build:** nothing. No connection, no timer, no lookup.
- **On, as the computer that is reached:** one connection to the relay. While nobody does anything that is about one request a minute and a ping every 15 seconds, measured with a local relay.
- **On the phone:** a connection only while the app is open, and during a Live call.
- **With Localhost Only or a public URL** the relay is not used at all, and a computer that was added with an address, for example
  of Tailscale, is reached at exactly this address, without iroh.

When the relay cannot be reached, the computer tries for a minute and then waits 1, 5, 15, and 60 minutes, or until its network
changes.

## Problems

| What you see | What to do |
|---|---|
| "The relay cannot be reached" | Is the week over, or the limit of the day used up? `curl <address>/ping` answers `200` while it runs, `410` when it has ended |
| The relay is connected, but the phone does not get through | The invitation is older than two minutes, or was used. Make a new one |
| `401` from the relay | It does not know the ID of this computer. Compare it with the deployment |
| **Direct** or **Internet** is never shown | See [the table above](#when-a-straight-connection-works). A guest Wi-Fi often separates its devices |
| The label is **Address** | This computer was added with its address and keeps using it. To use Smart Connect, pair again with an invitation |
| There is no label | The computer is not connected, or this is a public build |

The log has no addresses, keys, tickets, or codes of Smart Connect. Logs of iroh are off. `RUST_LOG=iroh=debug`
turns them on for your own search: they contain addresses and IDs, so do not share them.
