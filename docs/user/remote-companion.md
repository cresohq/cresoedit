# Remote Companion

The Remote Companion lets you follow and answer your agent chats from your phone or another browser. CresoEdit serves a small web app from your own computer; it is off by default and opens no port until you turn it on. There is also a [native app for Android and iPhone](#phone-app-for-android-and-iphone).

The header uses the desktop app icon, including when it follows the desktop theme. Reload the Companion after changing the icon.

## What you can do from the phone

- See every open project with live working and approval badges, and switch between them.
- Follow chats live (replies, thinking, tool calls, plans), send messages, attach or paste images, and cancel a turn. On a phone, **+** offers **Take photo** and **Choose images**. Messages show when they were sent; the **Message Times** switch in the app's menu hides them.
- Approve or reject tool permissions and plans (turn off with **Allow remote approvals**).
- Start new chats (provider, account, model), switch model, reasoning effort, or mode, and archive or restore chats.
- Swipe a chat in the list to the left to archive it: a short swipe shows the **Archive** button, a long swipe archives at once. Tap the message that appears to undo it. A chat with running or waiting work asks first.
- Swipe a chat to the right to mark it as one to come back to; the same swipe removes the mark. A short swipe shows the button, a long swipe applies it at once. The bookmark button at the top of an open chat does the same, for example with a mouse. Marked chats are highlighted here and on the desktop.
- Switch an existing chat to another provider or account with the two controls on the right below the chat title, for example when an account hit its usage limit. The chat keeps its messages, and each reply keeps the name of the agent that wrote it; after a provider switch your next message includes recent chat history. Claude Code chats can also switch between the account sign-in and the stored API key there. Like on the desktop, switching waits until the current turn finishes and no approval is pending; the phone says why when it cannot switch yet.
- See your usage limits: the left of the row below the chat title shows how much of the account's 5-hour limit is used, for example `5h 62%`. Accounts without a 5-hour limit show their first limit, or a fuller one that is at least 70% used. Tap it, or the gauge button at the top of the home screen, for **Usage**: every agent account that reports limits, with its plan, a bar per limit, the reset time, and how old the values are. **Refresh** reads them again. Limits of accounts are only read while you look at **Usage**. Accounts on an API key, Ollama, and custom servers have no limits to show, and usage-limit resets can only be redeemed on the desktop.
- Plan a message for later with **Plan for later** above the keyboard.
- Follow long chats on mobile data: only what is new in the open chat is sent, and on a slow connection the phone skips straight to the latest state.
- Send safely on a weak connection: when the phone gets no answer, it retries the message, and CresoEdit takes it only once. If it still gets no answer, the message goes back into the field with a note to check the chat first. Sending almost the same message to a chat again within two minutes (for example when dictation wrote it back into the field) asks **Send again?** first.
- See the Git branch, ahead/behind counts, and uncommitted files of each project.
- Start, pause, and stop Creso Pilot in its **Pilot** tab, and see the queue, results, and manual tests.
- Manage each project's **Routines** in its **Routines** tab: see the next run and last result, create routines with **New routine**, and use **Run now**, **Pause**, **Resume**, **Edit**, **Delete**, and **Stop** on each of them. The form has the same choices as on the desktop (see the `routines-and-tasks` topic). Changes show on the phone and the desktop at once.
  - Times and dates are those of the computer. When your phone is in another time zone, the tab and the form name the computer's.
  - Routines run agents without asking. The first routine of a project therefore needs **I understand**, unless you already confirmed it there on the desktop or for Creso Pilot.
  - With **Allow remote approvals** off, you can only pause, stop, and delete routines from the phone.
  - If the routine was changed or deleted elsewhere while you edit it, the phone tells you and keeps what you typed. You then choose whether to replace the newer version or to save yours as a new routine.

On a phone the app has a bottom navigation; in a desktop browser it shows the chat list and the chat side by side.

## Turning it on

1. Open **Settings → Remote**.
2. Turn on **Enable Remote Companion**.
3. Keep **Network access** on **Local Network (LAN)** and leave **Public URL** empty to use it on your Wi-Fi.

## Pairing a device

1. In **Settings → Remote**, click **Pair Device** (under **Pair a Phone or Browser**).
2. Scan the QR code with your phone on the same network, or open `http://<your-computer's-LAN-IP>:4789` and enter the one-time code.

Pairing codes expire after two minutes and work once. Each device gets its own token; CresoEdit stores only its hash. **Paired devices** lists the devices: revoke one or all at any time, and a revoked device is disconnected at once. **Disconnect This Device** on the phone does the same.

## Phone app for Android and iPhone

Besides the web app there is a native app for Android 8 and newer and for iPhones with iOS 16 and newer, with the same features and one more: it pairs with several computers. It is not in an app store yet. For Android, download it from GitHub; for the iPhone, [build it from the source code](https://github.com/cresohq/cresoedit/tree/main/mobile#building-for-the-iphone) (needs a Mac with Xcode).

### Install and update the Android app

1. On the phone, open the [phone app releases](https://github.com/cresohq/cresoedit/releases?q=mobile-v1) and download `CresoEdit-<version>-android.apk` from the newest one. The phone app has its own version number, independent of CresoEdit on the computer.
2. Open the downloaded file. The first time, Android asks whether your browser may install apps: allow it and go back.
3. Tap **Install**.

To update, download the newer file and open it the same way. It installs over the old version, and your paired computers stay. If Android says that the app conflicts with an existing one, the installed copy was built by someone else, for example by you from the source code: remove it first, then pair your computers again.

The app tells you about a newer version at the top of the start screen. **Download** opens its page on GitHub, and **Later** hides the hint until the next version. For this, it asks GitHub at most once a day, when you open it; no information about you or your computers is sent. Turn it off with **Check for Updates** in the app's settings. Each file has a `.sha256` file next to it, and `gh attestation verify <file> --repo cresohq/cresoedit` shows that GitHub built it from this repository.

### Help bring the app to Google Play

Google asks new developers to have at least 12 people test an app for 14 days in a row before it may go public on Google Play. To be one of them, join the [CresoEdit Android Testers](https://groups.google.com/g/cresoedit-android-testers/about) group with the Google account you use on your phone; **Google Play Testers** in the app's settings opens the same page. The test has not started yet. When it does, members of the group can install the test version from Google Play and should keep it for at least 14 days. Other members cannot see who is in the group. The app itself sends nothing when you join.

### Use the phone app

- **Pair:** tap **Scan QR Code** and point the camera at the code from **Pair Device**, or type the address and the one-time code. On Android 17 and newer the app asks for access to devices in the local network; without it, it cannot reach a computer on your Wi-Fi. The iPhone asks the same at the first connection: allow it and connect again if the first attempt failed. You can change it later in the iPhone's settings under **Apps → CresoEdit**.
- **Addresses on the iPhone:** `http://` works in your local network only. For Tailscale, another VPN, or the internet, iOS needs an `https://` address, see [Using it away from home](#using-it-away-from-home).
- **Several computers:** tap the computer's name at the top to switch, rename, remove, or pair another one. Each computer has its own access and its own status: connected, connecting, not reachable, or removed. When one is asleep or off, the app says so and offers **Retry**; the others stay usable.
- **Remove a computer:** the phone forgets it, and the computer drops the phone from **Paired devices** if it is reachable. Otherwise revoke the phone there yourself.
- **Settings** (gear button): **Appearance** follows the computer's theme, follows the phone's light or dark mode, or uses a theme you choose. **Message Times** hides the times. **Check for Updates** (Android) turns the search for a newer version of the app on or off. **Google Play Testers** (Android) opens the page where you can [sign up as a tester](#help-bring-the-app-to-google-play). **Licenses** shows the license of the app, where its source code is, and the notices of the libraries it contains.
- **Try the Demo** on the pairing screen shows the app with sample chats, without a computer.

The app is connected only while it is on the screen, and only to the computer you are looking at. It uses no battery or data in the background, and therefore shows no notifications while it is closed. Access tokens are encrypted on the phone and are not part of backups.

Behind an HTTPS reverse proxy, the app accepts the certificates the phone's browser accepts, including those of your own certificate authority when you installed it on the phone.

## Network options

| Setting | Key | Default | Meaning |
|---|---|---|---|
| **Network access** | `remote.bind_mode` | Local Network (LAN) | **Local Network (LAN)** listens on all interfaces for devices on your network; **Localhost Only (Reverse Proxy)** listens only on `127.0.0.1`, for use behind a reverse proxy or tunnel. |
| **Server port** | `remote.port` | 4789 | TCP port of the web app. |
| **Public URL (optional)** | `remote.public_url` | empty | The `https://` address the QR code points to behind a reverse proxy, for example `https://creso.example.com`. |
| **Allow remote approvals** | `remote.allow_approvals` | on | Paired devices may answer permission and plan requests, and create, edit, resume, and run routines. |

**Always-Available Projects** (`remote.pinned_projects`): **Add Folder…** or **Add Saved Project** pins a project so paired devices reach it while CresoEdit runs, even with its window closed. Projects with an open window are always reachable. A project with planned messages or running agent work also stays reachable until that work is done.

## Using it away from home

- **Tailscale:** run `tailscale serve --bg http://127.0.0.1:4789`, set **Network access** to **Localhost Only**, and **Public URL** to `https://<your-computer>.<your-tailnet>.ts.net`.
- **nginx or another HTTPS reverse proxy:** forward to `http://127.0.0.1:4789` with WebSocket upgrade headers (`Upgrade`, `Connection "upgrade"`) and long read timeouts, then set **Public URL**.
- Over HTTPS, Safari on iOS and Chrome on Android offer **Add to Home Screen** to install the Companion as an app.

## Keeping the computer awake

The phone only reaches a computer that is awake. By default CresoEdit keeps it awake while the Companion is on, as long as it runs on external power; on macOS, Windows, and KDE Plasma you do not need to change any system setting. Change this under **Settings → Application → Keep computer awake**, see [Keep computer awake](settings.md#keep-computer-awake).

What a new Mac does on its own:

- With the lid open or as a desktop Mac, it goes to sleep some time after the display turns off. CresoEdit prevents this; the display still turns off.
- With the lid closed and no external display, it sleeps at once, also on external power. CresoEdit cannot prevent this: leave the lid open.
- With the lid closed, external power, and an external display, it keeps running like a desktop Mac, so CresoEdit keeps it awake.

On battery the computer sleeps as usual, and a sleeping computer cannot be woken from the phone.

## Linux firewall

Many Linux distributions block incoming connections. If the QR code opens a page that hangs, allow the port: `sudo ufw allow 4789/tcp`, or `sudo firewall-cmd --add-port=4789/tcp --permanent && sudo firewall-cmd --reload`. In LAN mode, **Settings → Remote** detects an active `ufw` or `firewalld` and shows the command to copy with a **Recheck** button.

## Several CresoEdit windows

When several CresoEdit processes have the Companion on for the same port, one of them serves it and the others show **Served by another CresoEdit window** in **Settings → Remote**; pair and revoke devices in the one that serves. When it quits, another takes over within about a second and the phone reconnects on its own. When a program other than CresoEdit holds the port, CresoEdit tries again every 5 minutes; **Retry** tries at once.

## Security

- Off by default; nothing listens while it is off.
- Device tokens are random, sent in an `HttpOnly` cookie, and stored only as a hash (`remote-devices.json`, readable only by you on macOS and Linux; on Windows it has the permissions of your user profile folder).
- Requests that change something must come from the Companion itself or the configured **Public URL**, so other web pages on your computer cannot use the session.
- Settings, extensions, and Creso Pilot settings can only be changed on the desktop.
