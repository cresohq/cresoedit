# SSH projects

CresoEdit can open a folder on another machine over SSH and work in it like in a local project. It uses your own `ssh`, SSH config, keys, and ssh-agent as they are.

## Connecting

1. Choose **File → Connect to SSH Host…** (or `>Remote: Connect to SSH Host…` in Quick Open). The action has no default shortcut; give it one under **Settings → Keyboard Shortcuts** (`connect_ssh_host`).
2. Pick a host from your SSH config or type `user@host`.
3. Choose the folder to open.

Passwords, key passphrases, and unknown host keys are asked in the window. Passwords are never saved.

### On Windows

OpenSSH for Windows cannot share one login between commands, so every file operation, search, Git command, and terminal logs in on its own. CresoEdit cannot ask for anything while it does that:

- Sign in with a key that needs no passphrase, or load it into the **OpenSSH Authentication Agent** service (`ssh-add`).
- Connect to the host once with `ssh` in a terminal so its host key is in `known_hosts`.

Without that, connecting fails with a message that says which of the two is missing. Each operation takes a little longer than on macOS and Linux because it logs in again.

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
