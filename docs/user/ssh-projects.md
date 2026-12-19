# SSH projects

The experimental Windows build recognizes SSH paths but cannot open SSH connections. It requires a private socket transport that is currently available only on Unix.

CresoEdit can open a folder on another machine over SSH and work in it like in a local project. It uses your own `ssh`, SSH config, keys, and ssh-agent as they are.

## Connecting

1. Choose **File → Connect to SSH Host…** (or `>Remote: Connect to SSH Host…` in Quick Open). The action has no default shortcut; give it one under **Settings → Keyboard Shortcuts** (`connect_ssh_host`).
2. Pick a host from your SSH config or type `user@host`.
3. Choose the folder to open.

Passwords, key passphrases, and unknown host keys are asked in the window. Passwords are never saved.

## What runs where

- Files are read and saved on the host. You can create, rename, and delete files there as in a local project.
- Terminals, tasks, project search, Quick Open, Git, and agent chats run **on the host**. When the connection is down they report it instead of running on your computer.
- The Claude Code API key stored in CresoEdit is never sent to an SSH host.
- Local projects never start `ssh`.

## Connection status

The status bar shows **SSH: user@host** while a remote project is open. When the connection drops, it turns red: open tabs keep their unsaved changes, saving reports the error, and a click on it reconnects. A save that is cut off leaves the file on the host as it was.

## Watching for outside changes

To notice files changed on the host outside CresoEdit, CresoEdit offers to install a small helper script in `~/.cache/cresoedit` on the host. It is only installed after you agree. **Not Now** is remembered for that host (`remote_helper_declined` in `config.toml`), and `>Remote: Install Watch Helper` in Quick Open offers it again.

## Requirements

- An `ssh` client on your computer and an SSH server on the host.
- For Git, agents, and tasks: the tools installed **on the host** (for example `git` and the agent CLIs).
