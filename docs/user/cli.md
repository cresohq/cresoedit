# Agent chat in the terminal (`cresocli`, Beta)

`cresocli` is a separate command-line program that starts an agent chat in the current folder. It needs neither the CresoEdit app nor a display, so it also works over SSH. It uses the agent CLIs installed on the computer and their existing sign-ins.

`cresocli` is a **Beta**: it is published with every CresoEdit release and has the same version, but some things are [still missing](#still-missing).

## Install

`cresocli` runs on macOS 13 or later (Apple Silicon) and on Linux (x86_64 and aarch64). On Linux it is one static program that needs no particular distribution, glibc version, or graphics driver. The CresoEdit app does not contain it, and it does not need the app.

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

The macOS program is signed and notarized by Apple. macOS checks that online when you start it for the first time, so be connected to the internet then.

Update it with [`cresocli update`](#updates). To remove it, delete `~/.local/bin/cresocli`.

### From source

With [Rust](https://rustup.rs), on macOS or Linux:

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

This downloads the latest release, checks it against its checksum, and replaces the program you started. If anything fails, the version you have stays. It needs permission to write to the folder of `cresocli`; in `/usr/local/bin`, for example, run it with `sudo`. If Homebrew, Cargo, or a package manager installed `cresocli`, it changes nothing and tells you how to update instead.

When you start a chat, `cresocli` asks GitHub at most once a day whether there is a newer release, without delaying the chat. If there is one, a line starting with `[update]` tells you so, at the start or the end of a chat. To turn this off, turn off **Check for updates automatically** in the CresoEdit app, or set `auto_check_updates = false` in its [`config.toml`](settings.md). `cresocli update` still works then.

## Start a chat

```bash
cd my-project
cresocli --list-providers      # installed agents and their accounts
cresocli --provider claude     # start a chat
```

| Command or option | Does |
|---|---|
| `update` | Installs the latest release (see [Updates](#updates)) |
| `--list-providers` | Lists the agents, whether they are installed, and their accounts |
| `--provider <id>` | Agent to start, for example `claude`, `codex`, or `cursor` |
| `--profile <name>` | Account to use, by its ID or label |
| `--model <id>` | Model for this chat |
| `--plain` | Use plain-text output instead of the interactive terminal UI |
| `--dangerously-skip-permissions` | Auto-approve unique allow-once permission requests for this run only (prints a warning and logs every approval; plans and unrecognized requests still ask) |
| `--delegate` | Let the agent hand subtasks to other agents (terminal UI only, see [Subagents](#subagents)) |
| `--help`, `--version` | Show the help or the version |

In an interactive terminal, `cresocli` opens a full-screen TUI with a scrollable transcript, multi-line composer (`Alt+Enter` or `Shift+Enter` for a newline, `Enter` to send), `/` command autocomplete, and scrollable approval overlays where **Deny** is preselected by default. Pass `--plain` (or pipe stdin/stdout) to use plain-text mode. `/provider [id]`, `/profile [name]`, and `/model [id]` switch agents, accounts, or models in place (the current session stays until the new one is connected and a running answer has ended; the next message hands over the chat history). `/usage` displays reported tokens and quota windows. `/cancel` (or `Esc` while working) stops the current answer and denies every open request. `/quit`, `/exit`, `Ctrl+C`, or `Ctrl+D` end the chat and the agent.

## Permissions and plans

`cresocli` always starts agents in the mode that asks first. When an agent wants permission, type the number of an option, `y` to allow it once, or `n` to deny. Pressing Enter without an answer denies. In the terminal UI, keys do not count as an answer while you are typing: pause briefly, then answer. Plans are shown in full and accepted with `y`; the agent then starts working on them. While a question is open, other output of the agent waits until you have answered.

Passing `--dangerously-skip-permissions` opts in for that single run only: `cresocli` prints a warning at startup, auto-approves requests that have a unique `AllowOnce` option, and logs every auto-approval. It never writes desktop settings and still asks for plans and ambiguous or unrecognized requests.

If several requests arrive at once, they wait in line and are asked one after the other. Commands are shown complete: control and invisible characters appear as text such as `\x1b`, so nothing in a command stays hidden.

## Subagents

With `cresocli --delegate`, the agent of the chat can hand subtasks to other agents. It uses the same settings as the app: only the agents allowed under **Settings → Delegation** are started, with the parallel and time limits set there.

- `/agents` lists the subagents of the chat. `/delegate off` stops the agent from starting more, `/delegate on` allows it again. Turning it on needs a chat started with `--delegate`.
- When a subagent needs permission, the question appears in your chat and names the subagent. With `--dangerously-skip-permissions`, requests of read-only subagents still ask.
- When background subagents finish, the agent continues on its own to look at their results, if **Wake the chat when a background subagent finishes** is on.
- `/cancel` or `Esc` stops the running answer together with all subagents.

## Settings

`cresocli` reads the accounts and provider settings of the CresoEdit app and never changes them. Your global `AGENTS.md` applies too.

## Still missing

- Chats are not saved: you cannot continue one later, and they do not appear in the app.
- At a usage limit, `cresocli` offers to switch the agent but never does it on its own.
- The [Remote Companion](remote-companion.md) cannot be started from `cresocli`.
- There is no `cresocli` for Windows and no `.deb` or pacman package.
