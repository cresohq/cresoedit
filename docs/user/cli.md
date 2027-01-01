# Agent chat in the terminal (`cresocli`)

`cresocli` is a separate command-line program for agent chats in the current folder. It needs neither the CresoEdit app nor a display, so it also works over SSH. It uses the agent CLIs installed on the computer and their existing sign-ins. If you use the app as well, both show [the same chats](#the-same-chats-in-the-app), live.

`cresocli` is published with every CresoEdit release and has the same version. A few things are [still missing](#still-missing).

## Install

`cresocli` runs on macOS 13 or later (Apple Silicon), on Linux (x86_64 and aarch64), and on Windows 10 and 11 (x64). On Linux it is one static program that needs no particular distribution, glibc version, or graphics driver; on Windows it needs no Visual C++ Redistributable. The CresoEdit app does not contain it, but [can install it](#from-the-cresoedit-app). It does not need the app.

### From the CresoEdit app

In CresoEdit, open **Settings → Application → Terminal Command** and choose **Install** next to **"cresocli" command**, or run **Install the "cresocli" Terminal Command** from the command palette (`>` in Quick Open). CresoEdit downloads the `cresocli` of its own version from GitHub, checks it against its checksum (on Windows also against CresoEdit's signature), and puts it into `~/.local/bin`, without `sudo`. On Windows the folder is `%LOCALAPPDATA%\Programs\cresocli`, without administrator rights.

- **`PATH`:** if your terminal does not look in `~/.local/bin`, the page shows the line to add and the file it belongs in. Open a new terminal afterwards. If you started CresoEdit itself from a terminal, the page notices the change only after a restart of CresoEdit. On Windows, click **Add to PATH** instead: it adds the folder to the `PATH` of your user, and terminals opened afterwards find `cresocli`.
- **Already installed:** if there is a `cresocli` from Homebrew, Cargo, a package, or by hand, the page shows its version and place, and CresoEdit leaves it alone. If your shell does not tell CresoEdit its `PATH`, the page says so, and you decide with **Install Anyway**.
- **Update:** run [`cresocli update`](#updates). An update of the app does not update it. If the app is newer and `cresocli` can no longer read its chats, `cresocli` says so and changes nothing until you update it.
- **Remove:** choose **Remove** in the same place. This deletes only the program and, on Windows, the `PATH` entry CresoEdit added; your chats and settings stay. If you replaced the file by hand, CresoEdit no longer treats it as its own and does not offer this.
- **If it fails:** without internet, with a wrong checksum, or without permission to write to the folder, nothing changes and the page says why. "Not available" means that the release of your CresoEdit version has no `cresocli` for this computer.

This is not the `cresoedit` command, which opens files and folders in the editor.

### Homebrew (macOS and Linux)

```bash
brew install cresohq/tap/cresocli
```

Update it with `brew upgrade cresocli` (`cresocli update` only reminds you of that) and remove it with `brew uninstall cresocli`.

### Download

Every [CresoEdit release](https://github.com/cresohq/cresoedit/releases/latest) has these files, each with a `.sha256` checksum file:

| System | File |
|---|---|
| Linux x86_64 | `cresocli-X.Y.Z-linux-x86_64.tar.gz` |
| Linux aarch64 | `cresocli-X.Y.Z-linux-aarch64.tar.gz` |
| macOS (Apple Silicon) | `cresocli-X.Y.Z-macos-arm64.tar.gz` |
| Windows (x64) | `cresocli-X.Y.Z-windows-x86_64.zip`, see [below](#windows) |

1. Download the file for your system and its `.sha256` file into the same folder.
2. Check the download in that folder (use the name of your file here and in step 3):

   ```bash
   sha256sum --check cresocli-X.Y.Z-linux-x86_64.tar.gz.sha256       # Linux
   shasum -a 256 --check cresocli-X.Y.Z-macos-arm64.tar.gz.sha256    # macOS
   ```

   With the GitHub CLI, `gh attestation verify <file> --repo cresohq/cresoedit` also proves that the file comes from CresoEdit's release workflow.
3. Put `cresocli` into a folder in your `PATH`, for example `~/.local/bin`:

   ```bash
   mkdir -p ~/.local/bin
   tar -xzf cresocli-X.Y.Z-linux-x86_64.tar.gz -C ~/.local/bin --strip-components=1 cresocli/cresocli
   cresocli --version
   ```

   If the shell does not find `cresocli`, add `export PATH="$HOME/.local/bin:$PATH"` to `~/.zshrc` or `~/.bashrc` and open a new terminal.

The macOS program is signed and notarized by Apple. macOS checks that online when you start it for the first time, so be connected to the internet then. Start it in the terminal, not with a double-click: macOS blocks downloaded terminal programs in the Finder ("Apple could not verify…"), even signed and notarized ones. The `README.txt` in the download explains the installation as well.

Update it with [`cresocli update`](#updates). To remove it, delete `~/.local/bin/cresocli`.

### Windows

The easiest way is [from the app](#from-the-cresoedit-app). Without the app, download the `.zip` and its `.sha256` file and run this in PowerShell, in the folder of the download:

```powershell
$zip = "cresocli-X.Y.Z-windows-x86_64.zip"
(Get-FileHash $zip).Hash -eq (Get-Content "$zip.sha256").Split(" ")[0]    # must say True
Expand-Archive $zip "$env:LOCALAPPDATA\Programs"
$folder = "$env:LOCALAPPDATA\Programs\cresocli"
[Environment]::SetEnvironmentVariable("Path", [Environment]::GetEnvironmentVariable("Path", "User") + ";$folder", "User")
```

Then open a new terminal and run `cresocli --version`. The program has no Authenticode signature, so Windows may ask before the first start, or Smart App Control may block it. Update it with [`cresocli update`](#updates). To remove it, delete the folder and its entry in the `PATH` of your user.

- **Terminals:** Windows Terminal, Windows PowerShell, PowerShell 7, and Command Prompt work. `Shift+Enter` makes a new line; `Alt+Enter` is the full screen of the terminal.
- **Agents:** `cresocli` starts agent CLIs only as `.exe` files, as [the app does](agents.md#providers-and-accounts). If one is missing, it names the command that installs it.
- **Umlauts and emoji in a pipe:** Windows PowerShell sends other programs plain ASCII. Run `$OutputEncoding = [Console]::OutputEncoding = [Text.UTF8Encoding]::new()` first.
- **[When you leave](#closing-the-terminal),** agents end with the last open program.

### From source

With [Rust](https://rustup.rs) (on Windows also with the Visual Studio C++ tools):

```bash
cargo install --locked --git https://github.com/cresohq/cresoedit creso-cli
```

Run the same command again to update, and `cargo uninstall creso-cli` to remove it.

### Switch from `creso`

In CresoEdit 4.6.0, this program was called `creso`. Only the name changed: commands, options, settings, and accounts are the same.

- **Homebrew:** `brew update && brew upgrade` replaces `creso` with `cresocli`.
- **Download:** `creso update` of 4.6.0 does not find the new files. [Install `cresocli`](#download) once and delete the old program, for example `~/.local/bin/creso`. `cresocli update` works from then on.
- **Cargo:** run `cargo uninstall creso-cli`, then the [`cargo install`](#from-source) command again.

## Updates

```bash
cresocli update
```

This downloads the latest release, checks it against its checksum, and replaces the program you started. On Windows, the download must also carry the signature of CresoEdit's release key. If anything fails, the version you have stays. Chats that are open in other terminals go on with the old version until you leave them. It needs permission to write to the folder of `cresocli`; in `/usr/local/bin`, for example, run it with `sudo`, and in `C:\Program Files` in a terminal opened as administrator. If Homebrew, Cargo, or a package manager installed `cresocli`, it changes nothing and tells you how to update instead.

When you start a chat, `cresocli` asks GitHub at most once a day whether there is a newer release, without delaying the chat. If there is one, a line starting with `[update]` tells you so, at the start or the end of a chat. To turn this off, turn off **Check for updates automatically** in the CresoEdit app, or set `auto_check_updates = false` in its [`config.toml`](settings.md). `cresocli update` still works then.

## Start a chat

```bash
cd my-project
cresocli --list-providers      # installed agents and their accounts
cresocli --provider claude     # start a chat
cresocli --continue            # go on with the last chat of this project
```

| Command or option | Does |
|---|---|
| `config` | Shows or changes accounts, providers, and delegation (see [Settings](#settings)) |
| `remote` | Lets you follow and answer your chats from your phone (see [Your phone](#your-phone-without-the-app)) |
| `update` | Installs the latest release (see [Updates](#updates)) |
| `-c`, `--continue` | Goes on with the latest chat of the project (see [Go on with a chat](#go-on-with-a-chat)). Without one, a new chat starts |
| `--list-providers` | Lists the agents, whether they are installed, and their accounts |
| `--provider <id>` | Agent to start, for example `claude`, `codex`, or `cursor`. Without it, the [default provider](#providers) starts, or an installed one if that is missing |
| `--profile <name>` | Account to use, by its ID or label |
| `--model <id>` | Model for this chat |
| `--mode <mode>` | Start in `ask` (default), `auto`, `plan`, or `full-auto` (see [Modes](#modes)) |
| `--effort <level>` | Start with this reasoning effort (see [Model and effort](#model-and-effort)) |
| `--plain` | Use plain-text output instead of the interactive terminal UI |
| `--dangerously-skip-permissions` | Auto-approve unique allow-once permission requests, only for the messages of this run (see [the difference to Full Auto](#full-auto-or---dangerously-skip-permissions)) |
| `--delegate` | Let the agent hand subtasks to other agents (terminal UI only, see [Subagents](#subagents)) |
| `--help`, `--version` | Show the help or the version |

In an interactive terminal, `cresocli` opens a full-screen chat. Replies are shown formatted: headings, bold text, lists, tables, and code. Select and copy text with the mouse as in any terminal. The line above the message names the model in use and its effort, the line at the bottom the mode.

With `--plain`, or when input or output is not a terminal, `cresocli` writes plain, unformatted text instead. There, only `/mode`, `/effort`, `/cancel`, and `/quit` are commands. When the input ends, for example in a pipe, `cresocli` ends as soon as the answer is finished.

## The same chats in the app

`cresocli` and the CresoEdit app show the same chats. A chat you start in the terminal appears in the open app by itself, and on a paired phone, with its answer, tool calls, questions, and plans while they happen. A chat you start in the app is in `cresocli` under `/chats`. You can write in either:

- **While the agent works,** a message goes into the queue of the chat, which everyone sees. `/queue` shows it, `/queue clear` drops it. If the queue is paused, for example after an interrupted answer, `/queue send` goes on.
- **A question** is answered once, in the app, on the phone, or in the terminal, and then disappears everywhere.
- **Mode, model, effort, agent, and account** belong to the chat, so a change shows everywhere.

Agents run in the [chat manager](agents.md#the-chat-manager), a program without a window that `cresocli` contains and starts by itself, so you need nothing else. Whichever program needs it first starts it, and the other one uses it. After an update or a crash of the chat manager, `cresocli` connects again; the message you are writing and your place in the chat stay.

### Which project a chat belongs to

The agent works in the folder you start `cresocli` in. If that is inside a project the app knows, the chat belongs to that project; with several, to the innermost one. Otherwise the folder becomes a project of its own.

### Go on with a chat

- `cresocli --continue` opens the latest chat of the project.
- `/chats` lists the open chats of the project. Type to search, and press `Enter` to open one.
- `/archive` moves the chat you are in to the archive and starts another one. While the agent works or messages wait, it changes nothing and tells you so.
- `/archived` lists the archived chats like `/chats`. Opening one takes it out of the archive.
- `/new` starts another chat.

### Closing the terminal

`/quit`, `Ctrl+C`, or closing the terminal does not stop a working agent. `cresocli` says so when it ends; `cresocli --continue` in the same folder or the app brings you back to the chat. To stop the answer, press `Esc` first. If the agent needs an answer while nobody has the chat open, a system notification says so (`notify_agent_questions` in [Settings](settings.md)).

On Windows, agents work only as long as CresoEdit or a `cresocli` is open. When you leave the last one, a working agent stops, and `cresocli` says so. The chat is saved up to there, and `cresocli --continue` goes on with it.

## Your phone without the app

```bash
cresocli remote                    # turn it on and pair a phone
cresocli remote status             # is it on, its address, the paired devices
cresocli remote revoke "My Phone"  # remove a device, by its name or ID
cresocli remote off                # turn it off and close the port
```

`cresocli remote` turns on the [Remote Companion](remote-companion.md), also on a computer without a display that you reach over SSH. It shows a QR code for the [CresoEdit phone app](remote-companion.md#phone-app-for-android-and-iphone), with the address and the one-time code as text. With [Smart Connect](remote-companion.md#smart-connect-beta) on, it also shows an invitation to paste for devices in other networks. In a terminal that is too small for the QR code, and in a pipe, you get the text alone. The code works once, for two minutes; run the command again for another phone or a new code. `Ctrl+C` stops waiting for a phone and leaves the Companion on.

- **It stays on** after the command ends and after you close the terminal or the SSH connection, until `cresocli remote off`. Without `cresocli remote`, no chat opens a port. [What ends it](remote-companion.md#while-cresoedit-is-closed) besides that: logging out at the computer itself, and a restart. Run `cresocli remote` again then; paired phones stay paired.
- **On Windows** it stays on only while the command, a chat, or the app is open. After pairing, the command therefore keeps running; `Ctrl+C` ends it. For another phone, run it again in a second terminal. The first time, Windows asks whether `cresocli` may use the network: choose **Allow**, or the phone does not reach it.
- **On the phone** you see the chats of every project on this computer that has chats or that the app opened, and of the project you ran the command in. You can start new ones there, write, answer questions and plans, and stop an agent. Nothing is allowed without your answer. A project that is new later appears after the next `cresocli remote`, or while an agent works in it.
- **Your other computers and tablets:** in a new setup, they are [connected with each other](remote-companion.md#connect-all-your-devices), and the command says so first. `connect_devices = false` under `[remote]` turns it off.
- **Smart Connect (beta):** when [Smart Connect](remote-companion.md#smart-connect-beta) is on (`smart_connect = true` under `[remote]`, or enabled in the app), `cresocli remote` prints the one-time invitation too and includes it in the QR code, so paired devices can reach the computer from other networks without a VPN.
- **With the CresoEdit app** it is the same server with the same devices. An open app takes the change over, and what you change there shows in `cresocli remote status`.
- **Creso Pilot, routines, and Live** need the app to be open on the computer.
- **If a phone does not reach the address,** it has to be in the same network, and a [firewall](remote-companion.md#linux-firewall) may block the port; `cresocli remote` names the command that opens it. For access from elsewhere, see [Using it away from home](remote-companion.md#using-it-away-from-home). On a rented server, do not leave the port open to the internet: put it behind a VPN or HTTPS.

The command changes `enabled` and `stay_reachable` under `[remote]` in [`config.toml`](settings.md#remote) and nothing else there, except that a new file also gets `connect_devices`. The port, the network it listens on, a public address, and approvals from the phone are read from the same place.

## Commands and keys

Type `/` to see all commands, those of `cresocli` first and then the commands and skills the agent offers. After a command, its values are suggested: modes, effort levels, models, agents, and accounts. `Down` and `Up` highlight an entry, `Enter` runs it, and `Tab` only completes it. Without a highlighted entry, `Enter` runs exactly what you typed. If nothing has that name, you see similar commands, and your text stays. To send a text that starts with `/` as a message, put a space in front; paths such as `/tmp/file` are always sent.

Type `@` to add the path of a project file to your message. Files that Git ignores are not suggested.

With **Settings → Agents → Suggest the next message** in the app, or `agent_prompt_suggestions = true` in [`config.toml`](settings.md), the empty input shows a suggested next message in gray after an answer. `Tab` inserts it, so you can change it before you send it. Like [in the app](agents.md), this works with Claude Code, usually from its second answer on, and uses a little of your account's limit. While no app is open, `cresocli` reads the setting when it starts. `--plain` shows no suggestions.

| Command | Does |
|---|---|
| `/mode [mode]` | Chooses what the agent may do without asking (see [Modes](#modes)) |
| `/effort [level]` | Chooses how much the model thinks (see [Model and effort](#model-and-effort)) |
| `/model [id]` | Switches the model |
| `/provider [id]`, `/profile [name]` | Switches the agent or the account. The current session stays until the new one is connected and a running answer has ended; your next message hands over the chat history |
| `/new` | Starts another chat; the current one stays saved |
| `/chats` | Searches and opens the chats of the project (see [Go on with a chat](#go-on-with-a-chat)) |
| `/archive` | Archives this chat and starts another one |
| `/archived` | Searches the archived chats and opens one again |
| `/queue [send\|clear]` | Shows the waiting messages, sends them, or drops them |
| `/usage` | Shows tokens and quota windows |
| `/delegate [on\|off]`, `/agents` | Allows subagents and lists them (see [Subagents](#subagents)) |
| `/cancel` | Stops the answer and denies every open request |
| `/clear` | Clears the transcript |
| `/thinking` | Shows or hides the agent's thinking |
| `/help` | Lists all commands and keys |
| `/quit`, `/exit` | Leaves the chat; a working agent [goes on](#closing-the-terminal) |

Without a value, `/mode`, `/effort`, `/model`, `/provider`, and `/profile` open a list.

| Key | Does |
|---|---|
| `Enter` | Sends the message, or runs the highlighted entry |
| `Alt+Enter`, `Shift+Enter` | New line. On Windows only `Shift+Enter` |
| `Tab` | Completes the highlighted entry, or the first one; in the empty input, inserts the [suggested next message](#commands-and-keys) |
| `Shift+Tab` | Next [mode](#modes) |
| `Up`, `Down` | Move through the suggestions or the lines of your message; from its first and last line, through earlier messages |
| `PageUp`, `PageDown` | Scroll the transcript |
| `Ctrl+T` | Shows or hides the agent's thinking |
| `Ctrl+L` | Clears the transcript |
| `Esc` | Stops the answer, or closes a list |
| `Ctrl+C`, `Ctrl+D` | Leave the chat; a working agent [goes on](#closing-the-terminal) |

## Modes

The mode decides what the agent may do without asking you. The modes are the same as in the app (see [Approvals](agents.md#approvals)):

| Mode | What the agent may do |
|---|---|
| **Ask** (`ask`) | Asks before commands, edits, and other tool calls |
| **Auto** (`auto`) | Allows safe actions in the project and asks for risky ones |
| **Plan** (`plan`) | Plans before it changes files. Only Claude Code has this mode |
| **Full Auto** (`full-auto`) | Runs everything without asking |

- Every new chat starts in **Ask**, whatever the app is set to. Start in another mode with `--mode auto`.
- `/mode` opens the list, `/mode plan` switches directly, and `Shift+Tab` goes to the next mode: Ask, Auto, Plan. It never turns on Full Auto.
- You can switch during an answer. A request that is already open still waits for you: with `Shift+Tab`, the new mode starts after your answer.
- The mode stays when you switch the agent, the account, or the model. If the new one has no plan mode, the chat goes back to Ask and tells you.
- [Subagents](#subagents) follow the mode; read-only ones always ask, and in Plan all of them do.

Which actions an agent asks about also depends on the agent. Codex, for example, runs commands inside its sandbox without asking. When a command needs to leave the sandbox, Codex asks you in **Ask** and **Auto**, also when its own configuration lets a reviewer of Codex decide.

### Full Auto or `--dangerously-skip-permissions`

- **Full Auto** is a mode: you can turn it on and off in the chat, and it approves everything, including what an agent asks in an unusual way. Claude Code then no longer asks at all.
- **`--dangerously-skip-permissions`** applies to the messages you send in this run and works next to the mode. In the same chat, messages from the app or the phone still ask. The app shows in the chat what was allowed this way. The agent still asks, and `cresocli` answers for you: only requests with exactly one option to allow something once, each with an `[auto-approved]` line in the chat. Plans, unclear requests, and requests of read-only subagents still wait for you. It prints a warning at the start.

Neither changes the settings of the app.

## Model and effort

The model in use and its effort stand above the message. `/effort` lists the levels the model has, and `/effort high` sets one. Not every model has levels; `cresocli` then tells you so. After a switch to a model without the current level, you see the level that applies instead.

The choice applies to this chat only. For the model new chats start with, use [`cresocli config provider model`](#providers).

## Permissions and plans

When an agent wants permission, type the number of an option, `y` to allow it once, or `n` to deny. Pressing Enter without an answer denies. In the terminal UI, keys do not count as an answer while you are typing: pause briefly, then answer. Plans are shown in full and accepted with `y`; the agent then starts working on them. While a question is open, other output of the agent waits until you have answered.

If several requests arrive at once, they wait in line and are asked one after the other. Commands are shown complete: control and invisible characters appear as text such as `\x1b`, so nothing in a command stays hidden.

## Subagents

With `cresocli --delegate`, the agent of the chat can hand subtasks to other agents. It uses the same settings as the app: only the agents allowed with [`cresocli config delegation`](#delegation) or in the app under **Settings → Delegation** are started, with the parallel and time limits set there.

- `/agents` lists the subagents of the chat. `/delegate off` stops the agent from starting more, `/delegate on` allows it again. Turning it on needs a chat started with `--delegate`.
- When a subagent needs permission, the question appears in your chat and names the subagent. With `--dangerously-skip-permissions`, requests of read-only subagents still ask.
- When background subagents finish, the agent continues on its own to look at their results, if **Wake the chat when a background subagent finishes** is on.
- `/cancel` or `Esc` stops the running answer together with all subagents.

## Settings

`cresocli` and the CresoEdit app share their settings, so you can set up `cresocli` without the app, and a change in one applies to the other. If the app is open, it takes a change over at once and keeps its own. Your global `AGENTS.md` applies too.

```bash
cresocli config             # show the settings and where they are stored
cresocli config --help      # all commands
```

Only `cresocli config` commands, `cresocli remote`, and `cresocli remote off` change settings. Starting a chat and the commands inside a chat never do. A wrong value or a settings file that cannot be read changes nothing: the command names the problem and ends with an exit code other than 0, so it also works in scripts. `<account>` is the ID or the name of an account. API keys are never shown.

### Accounts

| Command | Does |
|---|---|
| `cresocli config account list [provider]` | Lists the accounts; `*` marks the active one of each provider |
| `cresocli config account add <provider> <name>` | Adds an account and makes it the active one. Not for providers with a single sign-in: Antigravity, OpenCode, and Pi |
| `cresocli config account login <provider> [account]` | Signs in with the provider's own CLI, to the active account if you name none |
| `cresocli config account use <provider> <account>` | Makes an account the active one, which new chats use |
| `cresocli config account remove <provider> <account>` | Removes an account. Its folder with the sign-in stays, and the command names it |

### Providers

| Command | Does |
|---|---|
| `cresocli config provider list` | Lists the providers, whether they are on, and their models; `*` marks the default |
| `cresocli config provider enable <provider>`, `disable <provider>` | Turns a provider on or off. The default provider cannot be turned off |
| `cresocli config provider default <provider>` | New chats start with this provider. If its CLI is not installed, `cresocli` says so and starts the first installed provider that is on, unless you name a model or an account |
| `cresocli config provider model <provider> <model>` | New chats of the provider start with this model; `default` leaves the choice to its CLI. In a project where you picked another model in the app, that one stays |

### Delegation

| Command | Does |
|---|---|
| `cresocli config delegation on`, `off` | Lets chats hand subtasks to other agents, or not (see [Subagents](#subagents)) |
| `cresocli config delegation list` | Lists the allowed agents with their numbers |
| `cresocli config delegation add <provider> [options]` | Allows an agent |
| `cresocli config delegation set <agent> [options]` | Changes an allowed agent |
| `cresocli config delegation remove <agent>` | Removes an allowed agent |

`<agent>` is the number in the list, or the provider if only one agent has it. Options:

- `--account <account>`: the account; `active` always means the active one of the provider
- `--model <model>`: the model; `default` leaves the choice to the CLI
- `--role <role>`: a role such as `fast` or `review`, repeated for several. With `set`, they replace the old ones; `--no-roles` removes all
- `--provider <provider>`, `--enable`, `--disable`: only with `set`

The reasoning effort of an agent can be chosen in the app or in [`config.toml`](settings.md#delegation). The list shows it.

```bash
cresocli config account add claude Work
cresocli config account login claude Work
cresocli config delegation add claude --account Work --model opus --role review
cresocli config delegation on
```

A changed list of agents is written to `config.toml` as one list, without comments between its entries.

API keys and model servers can only be set up in the app. Your own roles and the limits for subagents can also be changed in [`config.toml`](settings.md).

## Still missing

- At a usage limit, `cresocli` offers to switch the agent but never does it on its own.
- There is no `.deb` or pacman package, no `winget` package, and no version for Windows on ARM.
