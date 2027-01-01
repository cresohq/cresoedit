# CresoEdit Remote Companion

Monitor and interact with all active CresoEdit agent chats across every open project window from your phone.

The native [phone app for iPhone, iPad, and Android](https://edit.creso.dev/phone/) pairs with one or more computers and also has Live voice calls, dictation, and notifications. It is free on the [App Store](https://apps.apple.com/app/id6852706717), and open to testers on [Google Play](user/remote-companion.md#get-the-android-app-as-a-tester) (source in [`mobile/`](../mobile/README.md)). CresoEdit on another computer opens the projects in [windows of its own](user/remote-companion.md#open-projects-of-another-computer). A browser only gets a page with links to both: the web app of earlier versions is gone.

| Several computers | Chats | Live chat | Plan approval | Light theme |
| --- | --- | --- | --- | --- |
| ![The phone app with the list of paired computers and their status.](media/phone-app-computers.webp) | ![The chat list of the phone app with chats that wait for an approval.](media/phone-app-chats.webp) | ![A chat in the phone app with a code block and a command to approve.](media/phone-app-chat.webp) | ![A plan with its steps and the buttons to approve or reject it.](media/phone-app-plan.webp) | ![The Git tab of the phone app in a light theme.](media/phone-app-light.webp) |

The Remote Companion is **disabled by default** — when off, CresoEdit opens no ports and spawns no background threads.

## Features
- **Work across multiple projects simultaneously:** Whenever you have several CresoEdit project windows open at once, all of them appear side-by-side in the project switcher with live working and approval badges — jump between projects and their chats in one tap.
- **Live agent chats:** Real-time streaming responses, collapsible thinking blocks, compact grouped tool calls, full Markdown plan viewer, send prompts, attach or paste images (large photos are scaled down), and cancel active turns.
- **Plan messages for later:** While the message field is focused, **Plan for later** above the keyboard picks a time; Send then plans the message on CresoEdit instead of sending it now (follows **Planned messages** in Settings → Agents). A project with planned messages stays in the Companion until they are sent or removed, and they are sent on time even without an open window or a Creso Pilot queue. On macOS and Linux, they are also sent after you close CresoEdit; on Windows, CresoEdit must keep running.
- **Approvals:** Approve or reject agent tool permissions and plans directly from your phone (can be disabled in Settings → Remote).
- **Model & runtime options:** Switch models, reasoning effort, or mode per chat.
- **New chats & archive:** Start new agent chats (choosing provider, profile, and model), inspect archived chats, and restore them to active sessions.
- **Usage limits:** A line above an open chat shows its account's limits and reset times; **Usage** lists every agent account that reports limits. Accounts are read only while that view is open.
- **Lightweight Git overview:** View current branch, ahead/behind counts, and uncommitted files (conflicted, staged, unstaged, untracked) per project.
- **Routines:** While **Routines** is on (Settings → Agents), a **Routines** tab lists each routine of the project with its schedule, next run, paused state, and last result, and opens the chat of its last run. **New routine**, **Edit**, **Run now**, **Pause**, **Resume**, **Stop**, and **Delete** do the same as on the desktop, in the time zone of the computer. Routines run agents without asking, so creating, editing, resuming, and running them needs **Allow remote approvals**.

![The Remote settings in CresoEdit with the Pair Device button.](media/remote-desktop.webp)

---

## Option 1: Direct Home Wi-Fi / LAN (No Reverse Proxy Required)

Works out of the box with zero extra infrastructure:

1. Open **Settings → Remote** (`⌘,` on macOS / `Ctrl+,` on Linux).
2. Turn **Enable Remote Companion** **On**.
3. Keep **Network access** on **Local Network (LAN)** (`0.0.0.0`) and leave **Public URL** empty.
4. Click **Pair Device** and scan the QR code in the phone app on the same Wi-Fi network (or type the address `http://<your-lan-ip>:4789` and the one-time code there).

### Linux firewall

Many Linux distributions enable a host firewall (`ufw` or `firewalld`) with a default-drop incoming policy. If the phone app cannot reach the computer after scanning the QR code, allow the Remote Companion TCP port (default `4789`):

```bash
# UFW (Ubuntu, Arch/Omarchy, etc.)
sudo ufw allow 4789/tcp
# Or restrict to your local subnet (replace with your LAN CIDR):
sudo ufw allow from 192.168.1.0/24 to any port 4789 proto tcp

# firewalld (Fedora, RHEL, etc.)
sudo firewall-cmd --add-port=4789/tcp --permanent
sudo firewall-cmd --reload
```

When UFW or `firewalld` is active on Linux, **Settings → Remote** also detects it in LAN mode and shows a copyable command with a **Recheck** button.

---

## Option 2: Behind a Local nginx Reverse Proxy (Custom Domain + HTTPS)

If you already run a local `nginx` with HTTPS certificates for your home network:

1. In **Settings → Remote**:
   - Set **Network access** to **Localhost Only (Reverse Proxy)** (`127.0.0.1`) — or keep **LAN** if nginx runs on a separate host in your network.
   - Set **Public URL** to your subdomain, e.g. `https://creso.example.com`, and click **Apply**.
2. Add an nginx server block with WebSocket upgrade headers:

```nginx
server {
    listen 443 ssl http2;
    server_name creso.example.com;

    ssl_certificate     /path/to/fullchain.pem;
    ssl_certificate_key /path/to/privkey.pem;

    location / {
        proxy_pass http://<MAC_LAN_IP_OR_127_0_0_1>:4789;
        proxy_http_version 1.1;

        # Required for live WebSocket streaming (/api/v1/ws)
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection "upgrade";

        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;

        proxy_read_timeout 3600s;
        proxy_send_timeout 3600s;
    }
}
```

3. Click **Show QR Code** in CresoEdit — the QR code now points directly to `https://creso.example.com/?pair=…`.

---

## Option 3: Tailscale Serve (Remote Access Anywhere with Automatic HTTPS)

If your Mac and phone are on the same Tailnet:

```bash
tailscale serve --bg http://127.0.0.1:4789
```

Then set **Network access** to **Localhost Only** and **Public URL** to `https://<your-mac>.<your-tailnet>.ts.net` in **Settings → Remote**.

---

## Several open CresoEdit windows

The [chat manager](user/agents.md#the-chat-manager) serves the Remote Companion for all windows and editors of a user, so it is served once, also while no editor is open. When another copy of CresoEdit (an older version, or a manager of its own data folder with the same paired devices) has it on for the same port, exactly one of them serves it. The others show **Served by another CresoEdit window** in **Settings → Remote** and stand by; pair and revoke devices in the one that serves.

When the serving process quits, crashes, or turns Remote off, one of the waiting processes takes the port over within about a second. Paired devices are shared, so the phone app reconnects on its own.

How it works: the serving process holds an OS lock file per port (`server-<port>.lock` in the `remote` folder next to `remote-devices.json`, `~/.local/state/cresoedit/remote` on Linux) and a small local socket next to it. Only processes that share the same paired devices hand the port over to each other. A debug build has paired devices of its own (`cresoedit-dev`) but reads the same settings, so next to an installed CresoEdit with Remote on, the one that starts second shows the port-in-use error. Start a debug build with a throwaway config, or with Remote off, to keep the port free. Waiting processes block on that socket in one background thread, with no polling and no timers; the OS wakes them when the serving process goes away. Turning Remote off in a waiting process ends its wait at once.

If a program that is not CresoEdit uses the port, Settings → Remote shows the port-in-use error as before. While Remote stays on, CresoEdit tries the port again every 5 minutes, so it comes online once the port is free; **Retry** tries at once.

---

## API: which channel carries what

The phone app talks to CresoEdit over two channels under `/api/v1`, and over two more for [Live calls](#live-calls) and for [reading replies aloud](#reading-replies-aloud). Each command exists on exactly one of them.

- **REST (`/api/v1/...`)** carries pairing, logout, and everything that reads or changes chats: listing projects and chats, chat details, sending a prompt, cancelling a turn, answering permission and plan prompts and [setup changes](#setup-changes-an-agent-proposes), switching model or other runtime options, creating, archiving, and restoring chats, queued and scheduled messages, provider models, the Git overview, and [routines](#routines). Approvals are checked here, against **Allow approvals from remote devices**; an answer to a request that is no longer open gets `409` with the reason as `error`.
- **WebSocket (`/api/v1/ws`)** carries the live event stream from CresoEdit to the phone (`resync`, chat, project, Git, Pilot, routines, and setting updates, notification hints). For phones whose app is closed, the same hints go encrypted through [our push server](../push/README.md): `GET`, `PUT`, and `DELETE /api/v1/notifications` tell a phone the public key to register with, take its push address and key, and forget them. `routines_updated` carries a project's whole routines list, or `null` when Routines were turned off. The phone sends only these commands over it:
  - `ping`, answered with `pong` to check that the connection is alive.
  - `refresh_git`, to reload a project's Git status at once.
  - `pilot_control`, to control Creso Pilot. `action` is `play`, `pause`, `stop`, `refresh` (reload the queue from GitHub while the Pilot is idle or paused), or `refresh_if_stale` (the same, but only when the queue is older than 60 seconds; sent when the Pilot screen opens). The Pilot overview in `pilot_updated` reports `queue_loading`, `queue_loaded_at` (Unix seconds), and `error` (what the desktop's Pilot view shows, for example why the queue could not be loaded). A desktop that does not know an action answers with `command_error`.

  - `watch_chat`, `confirm_chat`, and `unwatch_chat`, to follow the open chat (see below).

  Any other command is answered with a `command_error` event; the connection stays open.

### Automatic connections

While **Automatically connect my devices** (`remote.connect_devices`) is on, a phone that was paired by code brings devices together. Everything here is an addition to `/api/v1`; older apps and computers leave it out.

- **Identity:** every computer has a random ID (`host_id` in `/me` and in the answer to `/pair`), and every client names itself when it pairs (`client_id`, `kind`). Names are for people only.
- **`/me`** has `connect.computers` while this phone may bring others along.
- **`POST /connect/tickets`** makes a one-time ticket for one other client; it is used in place of a code at `/pair`. A ticket for a computer lasts seven days, one for a phone ten minutes.
- **`POST /connect/offers`** hands a computer the ticket of another one. `{"connected": false}` means that the other one does not answer yet; the computer keeps the offer and tries again when something happens.
- **`POST /connect/join`** asks a computer to get a ticket for this phone from a computer it knows.
- **Refusals** have a `code`: `off`, `not_allowed`, and `removed` (403), `unknown` (404), `refused` (409), `not_saved` (500), `not_reachable` (503).

### Other computers

CresoEdit on another computer does not use `/api/v1`. It pairs with the same one-time code or a [ticket](#automatic-connections) (`/api/v1/pair`) and then opens a WebSocket at `/api/computer/v1/ws` with its token as `Authorization: Bearer`. The connection carries the commands and changes that an editor and the [chat manager](user/agents.md#the-chat-manager) of one computer use (`crates/creso-chats-client/src/protocol/`), wrapped in the messages of `protocol/computer.rs`.

- **Versions:** the first message of each side names the version of the protocol it speaks and its release. If they do not fit, the connection ends and the client says which side needs an update. A message that is not known ends the connection; it is never guessed. A test compares the shape of the protocol with a recorded one, so a change cannot be made without raising the number.
- **What is allowed:** `crates/creso-chats/src/clients/computers/allowed.rs` names every command a computer may use, and refuses the rest. It checks on the serving side that the project is available to paired devices, that approvals are allowed, and that attachments come with their content. Environment variables and paths of other projects are never sent.
- **Lost connections:** requests have numbers and are settled once, so a request that is sent again after a lost connection is not carried out twice. The client gets the current state when it is back, not what it missed. On a slow connection the server waits until earlier changes arrived and then sends the newest state.
- **Revoking** a device closes its connection at once with code `4401`.
- The client connects only after a computer was added, waits longer after each failed attempt, and sends nothing while idle except the answers to the pings of the server.

### Smart Connect (test builds)

With the Cargo feature `smart-connect`, paired devices also reach the Companion over an encrypted line of iroh, straight or through a private relay. The same routes, tokens, and limits apply there, and only the pairing is open to a device that is not paired yet. It adds `/api/smart/v1/way`, which only exists on that line and renews what a device needs to find the computer again. See [Smart Connect test builds](smart-connect.md).

### Routines

`/me` reports `manage_routines: true` when these endpoints exist (older versions only have the list), and `time_zone`, the name of the computer's time zone if it is known, with `utc_offset_secs`, how far its clock is ahead of UTC now. All paths start with `/api/v1/workspaces/{workspace_id}`:

| Request | What it does |
| --- | --- |
| `GET /routines` | The list; `404` while Routines are off. |
| `GET /routines/new`, `GET /routines/{id}` | What the form shows: the fields with the full prompt, a `version`, `today` and the time zone of the computer, and whether Full Auto was confirmed in this project. |
| `POST /routines` | Creates a routine. `request_id` makes a repeat harmless; `confirm_full_auto` is needed once per project, and only sent after the user agreed. |
| `PUT /routines/{id}` | Changes a routine. `version` names what was loaded; when the routine changed since, nothing is saved. |
| `POST /routines/{id}/run` | Runs it now. `request_id` makes a repeat harmless. |
| `POST /routines/{id}/stop`, `/pause`, `/resume` | Like the buttons on the desktop. |
| `DELETE /routines/{id}` | Stops a running run and deletes the routine; its chats stay. |

A refused request answers with `error` (a text for the user) and `code`: `invalid` (`400`), `gone` (`404`), or `409` with `off`, `loading`, `unreadable`, `changed`, `confirm_full_auto`, or `running`. `not_saved` (`500`) means the change was made but could not be written to disk; the same request again retries that. While remote approvals are off, creating, editing, resuming, and running answer with `403`.

### Live calls

`/me` reports `chat_live: true` when CresoEdit has `GET /api/v1/live`, a WebSocket for talking to the agent of one chat (`crates/creso-live`). `live` is always `false`: apps up to 1.1.0 show their own Live area, which no longer exists, only when it is `true`. Only one call runs at a time. Text messages are JSON with a `type`; recorded examples of all of them are in `crates/creso-remote/tests/api-fixtures/calls.json`.

| The phone sends | Meaning |
| --- | --- |
| `start` | First message. `workspace_id` and `chat_id` name the chat, `language` is a tag such as `de-DE`, and `voice` is optional. With the `call_id` of a call that lost its connection less than 30 seconds ago, that call goes on; otherwise a new one starts. Without a chat (apps up to 1.1.0) the answer is `failed`. |
| `say` | A finished sentence of the user. It becomes a normal message of the chat, or answers a request, and silences the voice. `answers` is the `id` of the request whose question was played to its end right before; without it, a "yes" allows nothing. |
| `hearing` | Whether the user is speaking (`active`), so the computer does not start with news. Repeated every few seconds while the user goes on. |
| `hold` | The phone can neither listen nor play (`active`), for example during a phone call. |
| `interrupt` | Silences the voice. The chat works on. |
| `stop_work` | Stops the running turn of the chat, like **Stop** there. |
| `hang_up`, `ping` | End the call, check the connection. The chat works on after a call. |

| CresoEdit sends | Meaning |
| --- | --- |
| `started` | `call_id`, the agent, the voice in use, and all `voices`. |
| `state` | `connecting`, `listening`, `working`, or `speaking`, with the current `turn`. `working` tells whether the chat works, in whatever state, so that `stop_work` has something to stop. |
| `line` | A line of the transcript. The same `id` replaces the earlier text. |
| `request`, `request_done` | A permission or plan the user is asked about. `answer` is `voice` (a spoken yes or no is enough), `tap`, or `computer`. Buttons use the normal REST endpoints. |
| `asking` | The voice asks about the request `id` now. The phone shows that one. |
| `failed`, `ended` | Why the call cannot go on (`problem`; `chat` when the chat is closed or in the archive), and its end. |
| Binary message | Sound: 4 bytes with the turn (unsigned, little endian), then 16-bit mono PCM at 24 kHz. Sound of an earlier turn is dropped. |

The call runs in the editor and is a client of the chat like any other: it sends `SendPrompt`, `CancelTurn`, and the answers to requests, and speaks what the chat replies. It keeps no history of its own. While a phone is in a call with a chat, the chat manager adds a `<cresoedit-context>` note to what the agent gets, with the language and the wish for short, speakable answers (`crates/creso-chats/src/phone/spoken.rs`). The chat does not show it, and messages after the call go out without it. Code blocks and tables are not spoken (`crates/creso-live/src/speakable.rs`).

The computer decides what may be answered by voice (`crates/creso-live/src/risk.rs`); **Allow remote approvals** applies as everywhere. In a language without a checked list of yes and no words (`phrases/answers.rs`), every `voice` becomes a `tap`. The languages are those of the voice (`Language` in `phrases.rs`); a call with another `language` is held in English.

The voice is a program of its own, `cresoedit-voice` next to the CresoEdit program: `tts-server` of [qwentts.cpp](https://github.com/ServeurpersoCom/qwentts.cpp) at a pinned commit, built by `scripts/build-voice.sh` and part of the macOS bundle and the Linux and Windows packages. A development build has none; set `CRESO_VOICE_PROGRAM` to the path the script prints. On Linux the script needs CMake, a C++ compiler, `glslc`, and the Vulkan loader's development files (Ubuntu: `cmake g++ glslc libvulkan-dev`, Arch: `cmake gcc shaderc vulkan-icd-loader`). On Windows it runs in Git Bash and needs CMake, LLVM, and the C++ build tools of Visual Studio with their CMake component.

On Linux and Windows the program has libraries next to it (`libggml*.so`, `ggml*.dll`) and loads two of them when it starts: the graphics part, which needs `libvulkan.so.1` or `vulkan-1.dll` and is left out without it, and the best code for the processor. It always runs in its own folder, because it also looks for them in the current one. Before the first call it speaks a few words nobody hears on the graphics card (or integrated graphics, or the processor, whichever it finds first) and moves to the processor when that is not at least 1.5 times as fast as speech (`crates/creso-live/src/voice/device.rs`). When nothing is faster than speech, the call ends with `too_slow` before anything is played. Between 1.05 and 1.5 times, whole sentences are played (`voice/pace.rs`).

On Linux and Windows the script also builds `cresoedit-whisper` (`scripts/whisper/`, with whisper.cpp at a pinned commit) into the same folder. It runs the Whisper model of dictation and Live on a graphics card and shares the ggml libraries of the voice, which is why both are built together: their ggml must have the same version and settings. `crates/creso-speech/src/gpu.rs` starts it and talks to it over its input and output. Without a graphics card it says `none`, and CresoEdit runs Whisper itself on the processor, as it does after an error. In a development build, set `CRESO_WHISPER_PROGRAM` to its path.

On Windows the script applies `scripts/cmake/voice-windows-threads.patch` to ggml. ggml starts new threads for every step of its work, and Windows puts a new thread behind the others that wait for the same processor. While a build keeps every processor busy, the voice then nearly stands still. With the patch each thread prefers another processor, and CresoEdit gives the program the priority "above normal" (`voice/guard/job.rs`); it needs both. The same job object ends the voice when CresoEdit is killed.

### Setup changes an agent proposes

While a proposal is open, the chat detail has `pending_setup` with a `request_id`, the `reason`, and the `changes` (`area`, `title`, `old`, `new`, `note`, `checked`, and `on_computer` for changes that can only be confirmed there). Its summary has `has_pending_setup`, and the project counts the chats that wait only for such an answer in `setup_count`, not in `approval_count`: older apps would count something they cannot show. After an answer from anywhere, `setup_answered` names the proposal.

`POST /api/v1/workspaces/{workspace_id}/chats/{chat_id}/setup` with `{"request_id": "…", "accepted": true, "checked": [0, 2]}` answers it. `checked` has positions in `changes`; values are never sent. **Allow remote approvals** applies. A proposal that is no longer open, and a `checked` change with `on_computer`, are refused with `409`. The window that shows the dialog decides which answer was first and applies the changes (`crates/creso-ui/src/agent_setup/open.rs`).

### Searching chats

`/me` reports `chat_search: true` when CresoEdit has `POST /api/v1/workspaces/{workspace_id}/search` with the body `{"query": "…"}`. It searches titles, prompts, and replies of active and archived chats with the rules of the desktop search (`creso_agents::chat_search`) and answers with at most 50 `hits` and whether there are `more`. `message_index` is the position of the first matching message in the chat, `null` when only the title matches. The `snippet` comes in parts, and those with `match: true` are the words of the query. A new search does not replace a running one: close the connection of a search nobody waits for, and CresoEdit stops reading.

### Reading replies aloud

`/me` and the `host_settings_updated` event report `read_aloud: true` while **Read replies aloud** is on. The phone app then opens a WebSocket per reply:

`GET /api/v1/workspaces/{workspace_id}/chats/{chat_id}/messages/{message_id}/read-aloud`

CresoEdit sends the sound as binary messages (16-bit mono PCM at 24 kHz, little endian, without a header) and at the end one JSON text message with a `reason`: `done`, `stopped` (another reply or a Live call took the voice), or `failed` with a `message` for the user. The phone sends nothing; it stops the reading by closing the connection. The text comes from the active or archived chat on the computer, never from the phone. One reply is read at a time on the whole computer (`crates/creso-live/src/read_aloud.rs`).

With `?from=3` reading starts at that sentence of the text (counted from 0), and a JSON text message precedes the sound of every passage: `{"at": 3, "weights": [40, 25], "tempo": 100}` names its first sentence, how long each of its sentences is, about, and the speaking speed in percent. With it, the phone knows which sentence it plays and where to resume. CresoEdit up to 5.1 ignores `from` and sends no such messages.

With `?answer=1` only the final answer is read, without the notes the agent wrote between its tools. A chat message has `answer_start` when its turn ended by itself: the byte offset in the UTF-8 `text` where that answer starts: the last text the agent began after a tool. The phone uses it to notice that the answer to a dictated message is finished.

### Dictation

`/me` reports `dictation: true` when CresoEdit has `POST /api/v1/dictation`. The body is the recording: 16-bit mono PCM at 16 kHz, little endian, without a header, at most ten minutes. `/me` has that limit as `dictation_seconds`; CresoEdit up to 5.1 does not and takes 310 seconds, so the phone app cuts a longer recording at a quiet moment and sends the parts one after the other. The answer is `{"text": "…"}`, empty when nothing was said. The request changes nothing, so it can be repeated. The model, the vocabulary, and the language are those of dictation on the computer, and so is the loaded model (`crates/creso-ui-chat/src/phone_dictation.rs`). The sound is only in memory and never logged.

`POST /api/v1/dictation/prepare`, sent when the user starts to speak, loads the model. Both answer with `409` and a `code` when something is missing: `no_model`, `downloading`, or `not_open` (no editor is open). `503` with `failed` means that writing it down did not work.

### Live updates of the open chat

A chat can be megabytes long, so CresoEdit sends only what changed, and only for the chat the phone has open:

1. The phone connects to `/api/v1/ws?chat_deltas=1`. The `resync` event answers with `chat_deltas: true`.
2. It loads the chat with `GET …/chats/{chat_id}?live=1`. For active chats the reply contains `live_base`, the ID of exactly this state.
3. It sends `watch_chat` with a number of its choice (`watch`), `workspace_id`, `chat_id`, and `base` (the `live_base`). When CresoEdit no longer has that state, the first update carries the whole chat.
4. Each `chat_delta` event has `watch`, `seq`, and a `patch` to the chat detail (format: `crates/creso-remote/src/live/patch.rs`). The phone answers with `confirm_chat` (`watch`, `seq`).

At most three updates are unconfirmed at a time. On a slow connection the next one waits and then carries everything that happened meanwhile, so the phone never works through outdated states. For these clients, `workspace_chats_changed` leaves out `archived` and `providers` when they did not change.

A client that connects without `chat_deltas` gets a `chat_updated` event with the whole chat on every change of any chat.

API responses are compressed with gzip when the client accepts it.

---

## Security Model
- **Disabled by default:** No socket listens unless explicitly toggled on.
- **Short-lived one-time pairing codes:** Pairing challenges expire after 2 minutes, are single-use, and are rate-limited per client IP.
- **Hashed device tokens:** Paired devices receive a 256-bit random token, which they send as `Authorization: Bearer`. CresoEdit stores only the SHA-256 hash in `remote-devices.json` (`0600` permissions) — never plaintext tokens, and tokens are never passed in URL query strings.
- **Per-device revocation:** Revoke individual devices or all devices anytime in **Settings → Remote**. A revoked device's open connection is closed at once and the phone shows the pairing screen. Removing the computer in the phone app revokes the phone, too.
- **Origin check:** The WebSocket handshake is refused when the browser's `Origin` is neither the address the request was sent to nor the configured **Public URL**, so no other web page can use the API; requests that change something are checked the same way. Behind a reverse proxy that rewrites the `Host` header, set **Public URL**.
- **Versioned API (`/api/v1`):** Installed versions of the phone app keep working: the API only gets additions.
