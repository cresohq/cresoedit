# Agent chat in the terminal (`creso`, Beta)

`creso` is a separate command-line program that starts an agent chat in the current folder. It needs neither the CresoEdit app nor a display, so it also works over SSH. It uses the agent CLIs installed on the computer and their existing sign-ins.

`creso` is a **Beta**: it is published with every CresoEdit release and has the same version, but some things are [still missing](#still-missing).

## Install

`creso` runs on macOS 13 or later (Apple Silicon) and on Linux (x86_64 and aarch64). On Linux it is one static program that needs no particular distribution, glibc version, or graphics driver. The CresoEdit app does not contain it, and it does not need the app.

### Homebrew (macOS and Linux)

```bash
brew install cresohq/tap/creso
```

Update it with `brew upgrade creso` and remove it with `brew uninstall creso`.

### Download

Every [CresoEdit release](https://github.com/cresohq/cresoedit/releases/latest) has these files, each with a `.sha256` checksum file:

| System | File |
|---|---|
| Linux x86_64 | `creso-cli-X.Y.Z-linux-x86_64.tar.gz` |
| Linux aarch64 | `creso-cli-X.Y.Z-linux-aarch64.tar.gz` |
| macOS (Apple Silicon) | `creso-cli-X.Y.Z-macos-arm64.tar.gz` |

1. Download the file for your system and its `.sha256` file into the same folder.
2. Check the download in that folder (use the name of your file here and in step 3):

   ```bash
   sha256sum --check creso-cli-X.Y.Z-linux-x86_64.tar.gz.sha256       # Linux
   shasum -a 256 --check creso-cli-X.Y.Z-macos-arm64.tar.gz.sha256    # macOS
   ```

   With the GitHub CLI, `gh attestation verify <file> --repo cresohq/cresoedit` also proves that the file comes from CresoEdit's release workflow.
3. Put `creso` into a folder in your `PATH`, for example `~/.local/bin`:

   ```bash
   mkdir -p ~/.local/bin
   tar -xzf creso-cli-X.Y.Z-linux-x86_64.tar.gz -C ~/.local/bin --strip-components=1 creso/creso
   creso --version
   ```

   If the shell does not find `creso`, add `export PATH="$HOME/.local/bin:$PATH"` to `~/.zshrc` or `~/.bashrc` and open a new terminal.

The macOS program is signed and notarized by Apple. macOS checks that online when you start it for the first time, so be connected to the internet then.

`creso` does not update itself. To update, repeat these steps with the newer release. To remove it, delete `~/.local/bin/creso`.

### From source

With [Rust](https://rustup.rs), on macOS or Linux:

```bash
cargo install --locked --git https://github.com/cresohq/cresoedit creso-cli
```

Run the same command again to update, and `cargo uninstall creso-cli` to remove it.

## Start a chat

```bash
cd my-project
creso --list-providers      # installed agents and their accounts
creso --provider claude     # start a chat
```

| Option | Does |
|---|---|
| `--list-providers` | Lists the agents, whether they are installed, and their accounts |
| `--provider <id>` | Agent to start, for example `claude`, `codex`, or `cursor` |
| `--profile <name>` | Account to use, by its ID or label |
| `--model <id>` | Model for this chat |
| `--help`, `--version` | Show the help or the version |

Type a message and press Enter to send it. Every line is its own message, so do not paste text with several lines. `/cancel` stops the current answer and denies every open request. `/quit`, `/exit`, `Ctrl+C`, or `Ctrl+D` end the chat and the agent.

## Permissions and plans

`creso` always starts agents in the mode that asks first. When an agent wants permission, type the number of an option, `y` to allow it once, or `n` to deny. Pressing Enter without an answer denies. Plans are shown in full and accepted with `y`; the agent then starts working on them. While a question is open, other output of the agent waits until you have answered.

If several requests arrive at once, they wait in line and are asked one after the other. Commands are shown complete: control and invisible characters appear as text such as `\x1b`, so nothing in a command stays hidden.

## Settings

`creso` reads the accounts and provider settings of the CresoEdit app and never changes them. Your global `AGENTS.md` applies too.

## Still missing

- Chats are not saved: you cannot continue one later, and they do not appear in the app.
- You cannot switch the agent or account within a chat, and there is no fallback at a usage limit.
- The [Remote Companion](remote-companion.md) cannot be started from `creso`.
- There is no `creso` for Windows and no `.deb`, pacman, or AUR package.
