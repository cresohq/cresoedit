# Agent chat in the terminal (`creso`)

`creso` is a separate command-line program that starts an agent chat in the current folder. It needs neither the CresoEdit app nor a display, so it also works over SSH. It uses the agent CLIs installed on the computer and their existing sign-ins.

## Install

`creso` is not part of the app downloads yet. Install it from the repository on macOS or Linux with [Rust](https://rustup.rs):

```bash
cargo install --locked --git https://github.com/cresohq/cresoedit creso-cli
```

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

## Settings and limits

- `creso` reads the accounts and provider settings of the CresoEdit app and never changes them. Your global `AGENTS.md` applies too.
- Chats are not saved and do not appear in the app.
- Switching the agent or account within a chat and falling back at a usage limit are not available yet.
