# Remaining manual checks

## #192 — An authenticated older GitHub CLI

1. Sign in with an older `gh` version that rejects `gh auth status --active`.
2. Open **Pull Requests** and **Creso Pilot** in a test repository with a GitHub remote. Both should recognize the sign-in and load their lists.

## #200 — Explorer symlink actions (interactive UI & macOS)

1. In a scratch project, create a symlink to an in-project folder (`ln -s real_dir dir_link`), a symlink to an external file (`ln -s /tmp/outside.txt ext_link`), and a dangling symlink (`ln -s missing broken_link`).
2. In the Explorer sidebar, test Delete, Duplicate, Copy/Paste (`Cmd/Ctrl+C` + `Cmd/Ctrl+V`), drag-and-drop Move (including dragging `dir_link` into `real_dir` and pasting while `dir_link` is selected), and Undo (`Cmd/Ctrl+Z`) on each symlink.
3. Verify each operation acts on the symlink itself while leaving `real_dir` and `/tmp/outside.txt` untouched, and that Undo restores the symlink rather than copying targets.

## #212 — Remote Companion settings toggle & macOS quit under stuck connections

1. Enable Remote Companion, then hold open a raw TCP connection with an incomplete HTTP header (`printf 'GET /api/v1/health HTTP/1.1\r\nHost: x\r\n' | nc 127.0.0.1 <port>`).
2. In **Settings → Remote Companion**, toggle Remote Companion off, then back on (and also test changing port/bind mode). The UI should stay responsive and re-enabling on the same port should succeed after the ~2 s shutdown window.
3. On macOS, quit CresoEdit while a client holds an open incomplete HTTP connection or an unanswered `/models` or `/restore` request; the app should quit cleanly within a few seconds without freezing.

## #242 — Live agent sessions in Auto approval mode

1. Start an agent chat (e.g. Claude Code, Cursor, or GitHub Copilot) with approval mode set to **Auto**.
2. Confirm safe commands (`cargo test`, `git status`) and edits inside the workspace auto-approve without prompting.
3. Ask the agent to edit a file outside the workspace (e.g. `~/.zshrc`) or run a command with a dangerous flag or shell chaining (`ls & echo hi`, `find . -delete`, `git push --force`, `npm run ...`); confirm CresoEdit prompts for approval instead of auto-approving.

## #263 — Rapid Creso Pilot settings edits in the UI

1. Open Creso Pilot in a repository with queued issues.
2. Rapidly toggle Pilot settings (notifications, per-issue provider/thinking overrides, pickup label) in quick succession.
3. Confirm no save error banner appears, quit and reopen CresoEdit, and verify the latest chosen settings persisted cleanly in `settings.json`.

## #265 — Built Linux AppImage with `zsh`

1. Build or launch the Linux AppImage on a machine with `zsh` installed and set `zsh` as the integrated terminal shell.
2. In the integrated terminal (and via an agent running a shell command), run `env | grep -E '^(ARGV0|APPIMAGE|APPDIR|OWD)='` (should print nothing) and `cargo --version` / `rustc --version` (should succeed without `unknown proxy name`).
3. Confirm **Check for Updates** in the AppImage build still detects the running AppImage package.
