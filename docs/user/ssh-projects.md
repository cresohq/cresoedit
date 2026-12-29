# SSH projects

CresoEdit can open a folder on another machine over SSH and work in it like in a local project. It uses your own `ssh`, SSH config, keys, and ssh-agent as they are.

## Connecting

1. Choose **File → Connect to SSH Host…** (or `>Remote: Connect to SSH Host…` in Quick Open). The action has no default shortcut; give it one under **Settings → Keyboard Shortcuts** (`connect_ssh_host`).
2. Pick a host from your SSH config or type `user@host`.
3. Choose the folder to open.

Passwords, key passphrases, and unknown host keys are asked in the window. Passwords are never saved.

### On Windows

OpenSSH for Windows cannot share one login between commands, so every file operation, search, Git command, and terminal logs in on its own. Each operation takes a little longer than on macOS and Linux because of that.

- The first login asks in the window as on macOS and Linux: whether to trust an unknown host key, your password, or your key passphrase.
- A password or passphrase that worked is kept in memory for this connection only and answers the later logins, so you type it once. It is never saved, and it is gone when you disconnect or quit CresoEdit. A later login gets one try with it: when the password changed on the host, the operation fails instead of locking your account, and reconnecting asks again.
- One-time codes, other questions, and a bare `Password:` that does not name the user and host (older servers, jump hosts) are not answered again. For hosts that ask for one at every login, use a key or `ssh-agent` (the **OpenSSH Authentication Agent** service with `ssh-add`).
- Terminals on the host ask for passwords in the terminal itself.

## What runs where

- Files are read and saved on the host. You can create, rename, and delete files there as in a local project.
- Terminals, tasks, project search, Quick Open, Git, and agent chats run **on the host**. When the connection is down they report it instead of running on your computer.
- The Claude Code API key stored in CresoEdit is never sent to an SSH host.
- Local projects never start `ssh`.

## Connection status

The status bar shows **SSH: user@host** while a remote project is open. The login ends when you quit CresoEdit. On macOS and Linux it stays open as long as an [agent goes on working](agents.md#agents-go-on-while-cresoedit-is-closed) on that host. If the connection drops while CresoEdit is closed, a login that needs a password or an unknown host key waits until you open CresoEdit again. When the connection drops, it turns red: open tabs keep their unsaved changes, saving reports the error, and a click on it reconnects. A save that is cut off leaves the file on the host as it was. On Windows, CresoEdit notices the drop with the next operation on the host.

## Watching for outside changes

To notice files changed on the host outside CresoEdit, CresoEdit offers to install a small helper script in `~/.cache/cresoedit` on the host. It is only installed after you agree. **Not Now** is remembered for that host (`remote_helper_declined` in `config.toml`), and `>Remote: Install Watch Helper` in Quick Open offers it again.

## Requirements

- An `ssh` client on your computer and an SSH server on the host.
- For Git, agents, and tasks: the tools installed **on the host** (for example `git` and the agent CLIs).
