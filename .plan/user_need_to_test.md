# Remaining manual checks

## #192 — An authenticated older GitHub CLI

1. Sign in with an older `gh` version that rejects `gh auth status --active`.
2. Open **Pull Requests** and **Creso Pilot** in a test repository with a GitHub remote. Both should recognize the sign-in and load their lists.

## #200 — Interactive Explorer sidebar UI with symlinks

1. In a scratch project with a directory symlink (`dir_link -> real_dir`) and a dangling symlink (`broken_link -> missing`), use the Explorer sidebar UI to drag-move `dir_link` into `real_dir`, Copy/Paste while `dir_link` is selected, Delete, and Undo (`Cmd/Ctrl+Z`).
2. Confirm the sidebar updates cleanly, `real_dir` stays intact, and Undo restores the symlinks.

## #212 — Toggling Remote Companion in Settings under a stuck connection

1. Enable Remote Companion and hold open a raw TCP connection with an incomplete HTTP header (`printf 'GET /api/v1/health HTTP/1.1\r\nHost: x\r\n' | nc 127.0.0.1 <port>`).
2. In **Settings → Remote Companion**, toggle Remote Companion off and back on (and change port/bind mode). The UI should stay responsive and re-bind cleanly on the same port after the ~2 s shutdown window.

## #242 — Live agent session in Auto approval mode

1. Start a live agent chat (e.g. Claude Code, Cursor, or GitHub Copilot) with approval mode set to **Auto**.
2. Confirm safe commands (`cargo test`, `git status`) and in-workspace edits auto-approve, while an out-of-workspace edit (e.g. `~/.zshrc`) or dangerous shell command (`ls & echo hi`, `find . -delete`, `npm run ...`) prompts for approval.

## #263 — Rapid Creso Pilot settings toggles in the UI

1. Open Creso Pilot in a repository with queued issues and rapidly toggle Pilot settings (notifications, per-issue provider/thinking overrides, pickup label).
2. Confirm no error banner appears and the latest settings survive a restart.

## #265 — Built Linux AppImage with `zsh`

1. Launch a built Linux AppImage on a machine with `zsh` set as the integrated terminal shell.
2. Run `cargo --version` and `rustc --version` in the integrated terminal (and via an agent subshell) and confirm they succeed without `unknown proxy name`.
3. Click **Check for Updates** in the AppImage build and confirm it still detects the AppImage package.
