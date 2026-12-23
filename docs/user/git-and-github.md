# Git and GitHub

CresoEdit has a Git panel for everyday Git work and, through the GitHub CLI (`gh`), views for pull requests and GitHub Actions. Git runs in the background with the `git` installed on your computer. Shortcuts are the macOS ones; on Linux use Ctrl in place of `⌘`.

## Windows debug builds

The GitHub Stars extension also looks for `git.exe` and `gh.exe` on PATH. Install Git for Windows and put `git.exe` on PATH. For GitHub views, put `gh.exe` on PATH or set `GH_BIN` to its full path. Restart CresoEdit after changing PATH. GitHub commands run without interactive prompts. If signed out, sign in with the GitHub CLI in a terminal.

The Windows gutter ignores LF versus CRLF differences when comparing the editor with HEAD. This leaves your Git line-ending settings unchanged. For case-only renames, use `git mv -f Old.txt old.txt` after checking the destination. If another program locks a file, close it before retrying a discard.

## The Git panel

Open it with `⌘⇧G` or the Git tab of the sidebar.

- **Changes:** staged, modified, untracked, and conflicted files of the repository and its submodules. Click a file to open its diff; stage, unstage, or discard files. Right-click for **Copy Path**, **Copy Relative Path**, and **Reveal in Finder** (**Show in File Manager** on Linux). File labels show the path or only the name (`file_display`).
- **Commit:** write a message or let an agent write it (the agent in `commit_message_agent`). Commit, Commit & Push, or Commit & Sync. With nothing staged, CresoEdit offers to commit all changes (Smart Commit, `git.suggest_smart_commit`). **Undo Last Commit** puts the commit's changes back into the staging area, also after a push (pushing again then needs a force push).
- **Sync** pulls and pushes the current branch; **Publish** pushes a new branch. The status bar has the same button next to the branch (`git.enable_status_bar_sync`).
- **More Actions** (`···`) has pull, push, fetch, stashes, and the panel's options (rebase on sync, auto stash, tags, force push, and others; see **Git panel options** in the `settings` topic). Force push is only offered with **Allow Force Push** on.
- **Stashes** and **submodules** have their own drawers in the panel.
- Git error dialogs have **Copy** (the whole error with the command output) and **Ask Agent** (opens a new chat with the error attached).

CresoEdit fetches the upstream branch in the background: every five minutes while the Git panel is hidden, every minute while it is visible, and every 20 seconds while it is focused.

### "Git does not trust this folder yet"

Git does not open a repository when another user owns its folder, which is also common on network shares (`\\server\share\…`). The Git panel then shows the command that allows this folder, for example:

```bash
git config --global --add safe.directory /srv/project
```

If you trust the folder, click **Copy Command** and run it in a terminal; for an SSH project, in a terminal on its host. On Windows use PowerShell or Git Bash, because CMD keeps the quotes around the path. The panel shows the repository a few seconds later, without a restart. CresoEdit never changes your global Git configuration itself.

## Branches

**Git: Switch Branch** (`⌘⇧B`) opens the branch switcher: search branches, see each one's last commit, switch, or create a **New branch**. The status bar shows the current branch and the number of changes.

## In the editor

- Gutter markers show added, changed, and deleted lines.
- **Inline blame** shows author, date, and commit summary at the end of the cursor line (`git.inline_blame`, on by default; also in the Git panel's menu).

## Commit identities (Git profiles)

Keep several identities (for example Work and Private) under **Settings → Git & GitHub → Git profiles → Manage…**. Each repository uses the profile you pick, shown as a chip in the status bar; CresoEdit writes its name and email into the repository's local Git config.

## Pull requests

Needs `gh` installed and signed in (**Settings → Git & GitHub** shows the state; **Install…** and **Sign in…** run the setup in the terminal).

Open the AI workspace (`⌘I`) → **Pull requests**. The list loads when the view opens and on **Refresh**; each row shows title, number, author, branches, and badges for draft, checks, and review state. Open a pull request to:

- read the description, changed files (click one for its diff), checks, reviews, and comments,
- **Check out** its branch (`gh pr checkout`),
- **Comment**, **Request changes**, or **Approve**,
- **Merge** with squash, merge commit, or rebase, optionally deleting the branch. The method is remembered per repository.

**Review with agent ▾** starts a chat "Review PR #N" in which an agent reviews the pull request without changing anything. When its turn ends, the findings are posted to the pull request as one review comment starting with "🤖 Agent review" (turn off with **Post agent reviews to GitHub**, `github_post_agent_reviews`).

**Fix and merge with agent ▾** appears when a merge fails, for example because of conflicts. The agent works in a separate worktree: it merges the base branch, resolves conflicts, runs the checks, pushes, and merges. It is not available for pull requests from forks.

## Actions

AI workspace → **Actions** lists the latest GitHub Actions runs with workflow, branch, commit, and status. Open a run to see its jobs and failed steps, read or copy a job's log, rerun failed jobs, cancel a run, or start a `workflow_dispatch` workflow with its inputs. Every action asks first.

Nothing GitHub-related runs while these views are closed.

## Creso Pilot

Creso Pilot works through issues labeled `agent:ready` and opens pull requests for them; see the `creso-pilot` topic.
