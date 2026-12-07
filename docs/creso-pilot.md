# Pull requests and Creso Pilot

CresoEdit works with GitHub in two places of the fullscreen AI workspace (⌘I). Both entries sit at the top of the left rail, above your chats:

- **Pull requests** lists the repository's open pull requests. You can review, comment, merge, and check them out, or hand them to an agent.
- **Creso Pilot** works through the repository's agent-ready issues on its own, one at a time, while you do something else.

Both are free when you do not use them. Nothing runs until you open the view, and nothing polls in the background.

## Requirements

Everything goes through the [GitHub CLI](https://cli.github.com) (`gh`). CresoEdit has no GitHub API client of its own.

- **Settings → Agents → GitHub** shows whether `gh` is installed and signed in.
- **Install…** runs `brew install gh` in the built-in terminal. Without Homebrew it opens the download page.
- **Sign in…** runs `gh auth login` in the built-in terminal. Follow the prompts there, then press **Check**.
- The project must be a Git clone of a GitHub repository with `origin` pointing at GitHub.

For the Pilot and for agent reviews you also need at least one agent CLI (Codex, Claude Code, Cursor, …). Install it under **Settings → Agents**.

## Pull requests

Open the AI workspace (⌘I) and choose **Pull requests**. The list loads when the view opens and when you press **Refresh**. Each row shows the title, number, author, branches, update date, and badges for draft, checks, and review state.

Click a pull request to open it:

| Part | What it does |
|---|---|
| **GitHub** | Opens the pull request in the browser. |
| **Check out** | Switches your project to the PR branch (`gh pr checkout`). Editors with unsaved changes block the switch; clean editors reload. |
| **Review with agent ▾** | Starts an agent chat that reviews the PR (see below). |
| **Merge method ▾** | Squash and merge, merge commit, or rebase and merge, and **Delete branch after merge**. CresoEdit remembers the method per repository. |
| **Merge** | Merges with the chosen method. Your own checkout is never touched. Branches of PRs from forks are never deleted. |
| **Comment / Request changes / Approve** | Uses the text in the message box. Request changes needs a message. Approve and Request changes are disabled on your own pull requests, which GitHub does not allow. |
| Description, files, checks, reviews and comments | Click a file to open its diff in the diff view. |

Error messages have a **Copy** button.

### Review with agent

**Review with agent ▾** opens a normal agent chat named "Review PR #N". Codex runs its built-in `/review`; other agents get a review prompt that tells them to read the PR with `gh pr view` / `gh pr diff` and not to change anything.

When the agent's turn ends, its findings are posted to the pull request as one review comment. The comment starts with "🤖 Agent review" and names the agent, so nobody mistakes it for a person's review. Turn this off under **Settings → Agents → GitHub → Post agent reviews to GitHub**; the findings then stay in the chat.

Clicking **Review with agent** again for the same PR and agent reuses that chat. If the review is still running, the chat is only shown. Otherwise the agent reviews the PR again, for example after new commits, and posts again.

### Fix and merge with agent

When a merge fails, for example because of conflicts or failed checks, a **Fix and merge with agent ▾** button appears under the error. Pick an agent:

1. CresoEdit creates a Git worktree with a copy of the PR branch, outside your project folder. Your checkout and open editors are not touched.
2. A chat "Fix and merge PR #N" starts in that worktree with the error message. The agent follows your `AGENTS.md` / `CLAUDE.md` and:
   - merges the base branch in and resolves the conflicts,
   - runs the project's checks,
   - pushes to the PR branch,
   - merges with your chosen method.
3. When the PR is merged or closed, CresoEdit removes the worktree.

The chat uses your normal approval settings, so you see and approve what it does. This is not available for pull requests from forks, because the agent cannot push to someone else's fork.

## Creso Pilot

Creso Pilot turns GitHub issues into pull requests (or merges) without you watching. It works for any repository, not only CresoEdit.

### Quick start

1. Label issues that are ready for an agent with `agent:ready`. Write them so a person could implement them without asking, and list open product questions under a heading like "Open questions".
2. Open the AI workspace (⌘I) → **Creso Pilot** → **Settings**.
3. Add at least one provider under **Providers** and pick its model. Press **Save**.
4. Press **Play**. The first time in a project, a warning explains that agents will run without asking; confirm it.
5. Follow the current issue in its chat ("Pilot #N: …"), or leave. You get a desktop notification after each issue.

### How an issue is worked on

1. **Pick.** The Pilot loads the open issues with the pickup label. Issues labeled `priority` go first, then the oldest. An issue that says `Depends on #N` waits until #N is closed.
   - **Platform labels.** An issue labeled `platform:linux` is only picked up by a Pilot running on Linux, and `platform:macos` only on macOS. On the other system it stays in the queue, greyed out with "Needs Linux" or "Needs macOS". The Pilot never starts it, does not retry it, and leaves its labels alone, so the Pilot on the right machine can still take it. An issue with both labels needs both systems, so no Pilot starts it. Issues without a `platform:` label run everywhere. This works in every project; only these two label names count.
2. **Prepare.**
   - The issue gets the `agent:working` label instead of the pickup label.
   - The Pilot fetches the base branch and creates a worktree on a new branch `pilot/<number>-<title>`, outside your project folder.
3. **Work.** The first provider of the list runs as a normal agent chat in that worktree, in full-auto mode: commands, edits, and pushes need no approval. The workflow prompt tells it to:
   - read the project's rules,
   - implement the issue with tests and run the checks,
   - review its own diff and fix what it finds,
   - commit and push,
   - open a PR (or let the Pilot merge),
   - finish with a short report.
4. **Finish.**
   - **Open a PR** (default): the agent's PR is kept. If the agent pushed commits but opened no PR, the Pilot opens it.
   - **Merge into the base branch**: once the agent reports passing checks, the Pilot merges the base branch into the issue branch, pushes the result to the base branch, comments on the issue, and closes it. A conflict stops here and the issue is marked failed.
5. **Clean up.** The worktree and the local issue branch are removed, the result is recorded, the agent's manual test notes are added to the list, and the next issue starts.

If the agent has a product question, it comments on the issue, sets `agent:blocked`, and the Pilot moves on. An issue that could not be finished gets `agent:failed` and a comment with the reason, so it is not picked again. To retry it, put the pickup label back.

### Controls

| Button | Effect |
|---|---|
| **Play** | Starts working through the queue. While waiting for a provider it reads **Retry now**. |
| **Pause** | Finishes the current issue, then stops picking new ones. |
| **Stop** | Cancels the agent, gives the issue back to the queue (pickup label restored), and removes its worktree. If the Pilot is preparing or finishing an issue at that moment, it shows **Stopping…** and waits for that step first. A finished PR is never undone. |

Stopping the Pilot's chat by hand in the agent panel also stops the Pilot.

A small indicator in the sidebar shows while the Pilot runs or is paused. Click it to open the Pilot view.

### Providers and fallback

The provider list is tried in order. Each entry has an account, a model, and a thinking level:
- **Account:** "Active account" follows the account selected for the provider under Settings → Agents; or pick a fixed profile.
- **Model:** the menu lists what the provider's CLI reports, fetched automatically when the settings open.
- **Thinking:** the thinking levels (reasoning effort) the provider's CLI reports for that model. "Default thinking" keeps the level you last used in this project's chats with that provider.

- If a provider fails (usage limit, not signed in, crash, protocol error), the next provider continues **the same issue** in the same worktree. It is told what happened and to keep the work done so far.
- If no provider is available, the Pilot waits and tries again after the retry interval (5 minutes by default). When a provider reported when its usage limit resets, the Pilot waits until then instead.
- From the queue you can give a single issue a different provider or model (**Default order ▾** next to the issue). That provider is tried first for that issue.
- Next to it, **Default thinking ▾** sets a thinking level for that one issue, alone or together with a provider. It wins over the provider's own level, for every provider that offers it, including on fallback and retry. Order: issue level → provider level → the project's last-used level.

### Settings

All settings are per project. Open them from the Pilot view; **Settings → Agents → GitHub → Creso Pilot** also has the notification switch and the full-auto confirmation.

| Setting | Default | Meaning |
|---|---|---|
| Providers | none | Order, agent, account, model, and thinking level (default: "Default thinking"). Play is disabled until there is one. |
| Pickup label | `agent:ready` | Issues with this label are worked on. Pick it from the repository's labels (with their open-issue counts) or type a new name. The label chip in the queue header opens the same picker. |
| Base branch | repository default | Worktrees start from it; PRs and merges target it. |
| When an issue is done | Open a PR | Or: merge into the base branch. |
| Retry interval | 5 min | Wait when no provider is available. |
| Environment variables | none | `KEY=value` per line, set for every agent run. `{project}` is the project folder, e.g. `CARGO_TARGET_DIR={project}/target` to share a build cache. |
| Workflow prompt | built-in | See below. |
| Desktop notifications | on | Issue done, queue empty, no provider available. |
| Full-auto confirmation | not given | Asked before the first Play; **Revoke** to be asked again. |

### Workflow prompt

The built-in prompt works for most projects because it tells the agent to follow the project's own `AGENTS.md`, `CLAUDE.md`, `CONTRIBUTING`, and `README`. To change it, press **Edit in editor**. CresoEdit creates `workflow.md` with the built-in text in the project's Pilot folder and opens it in the editor. Changes apply from the next issue. **Reset to default** deletes the file.

These placeholders are replaced before each run:

| Placeholder | Value |
|---|---|
| `{issue_number}`, `{issue_title}`, `{issue_url}` | The issue. |
| `{repo}` | `owner/name`. |
| `{base_branch}`, `{branch}` | Base branch and the issue branch. |
| `{worktree}` | The worktree folder. |
| `{finish_mode}` | "open a pull request against …" or "merge into …". |
| `{finish_steps}` | The matching instructions for the last step. |
| `{blocked_label}`, `{working_label}` | `agent:blocked`, `agent:working`. |

Keep the report at the end of the prompt. The Pilot reads it from the agent's last message:

```text
PILOT-RESULT: done | blocked | failed
PILOT-CHECKS: passed | failed
<!-- manual-test -->
## #12 Title
**What changed:** …
1. Steps to try it …
<!-- /manual-test -->
```

### Results and manual tests

The Pilot view lists:
- the current issue, with phase, provider, branch, and start time,
- the queue,
- the last results (merged, PR open, blocked, failed) with links.

**Archive all** in the results header moves every result to the archive, so the list shows what is new. It asks first when a result still needs you (failed, blocked, or a pull request still open). The archive button on a row archives just that result. **Archived (N)** below the results lists the archived ones, newest first; **Restore** puts one back. Archiving only hides results: branches, worktrees, pull requests, and chats are left alone.

**Manual tests** collects the agent's test notes after each issue. Tick an entry when you tested it, remove it, or press **Open file** to edit `manual-tests.md` in the editor.

### Where things are stored

Nothing is written into your repository. Per project, CresoEdit keeps a folder under its app data (`~/Library/Application Support/CresoEdit/pilot/<project>-<hash>/` on macOS):

| File | Content |
|---|---|
| `settings.json` | Pilot settings. |
| `workflow.md` | Edited workflow prompt (only if you edited it). |
| `manual-tests.md` | Manual test list. |
| `results.json` | The last 50 results. |
| `results-archive.json` | Archived results (the newest 500). |
| `github.json` | Remembered merge method of the PR view. |
| `worktrees/`, `pr-worktrees/` | Temporary worktrees of running issues and of "Fix and merge" chats. |

### Remote Companion

The Companion has a **Pilot** tab per workspace. It shows:
- the Pilot's state,
- the current issue with phase, agent, and elapsed time, plus **Open chat**,
- the queue and the last results with GitHub links (archived results are left out),
- the manual test list, read-only.

It updates live. Finished issues and "no provider available" also show up as alerts.

You can also control the Pilot from the phone:
- **Start** (or **Resume**) appears once the Pilot is set up: at least one provider, the full-auto warning confirmed once on the desktop, and `gh` signed in. Otherwise the tab says what is missing.
- While it runs, **Pause** and **Stop** are shown, plus **Retry now** while it waits for a provider.

Settings can only be changed on the desktop. While a Companion client is connected, CresoEdit loads the Pilot settings of every open project, so this also works after a restart.

## Safety

- Pilot runs are full-auto: agents run commands with your user's permissions, push, and in merge mode change the base branch, without asking. Use the Pilot only on repositories and issues you trust, and keep "Open a PR" when you want to review before anything lands.
- Work happens in separate worktrees, so your checkout and open editors are never changed by a run.
- Codex runs Pilot issues without its sandbox. ACP agents get all permission requests approved automatically.

## Troubleshooting

| Problem | What to do |
|---|---|
| "GitHub CLI (gh) is not installed / not signed in" | Settings → Agents → GitHub → Install… / Sign in…, then Check. |
| Play is disabled | Add a provider in the Pilot settings; make sure `gh` is signed in. |
| The queue is empty | Check the pickup label, that the issues are open, and that `Depends on #N` issues are closed. |
| An issue shows "Needs Linux" / "Needs macOS" | It carries a `platform:` label for the other system. Run the Pilot on that system, or remove the label if the issue does not need it. |
| An issue keeps failing | Read the Pilot's comment on the issue and the run's chat, fix the issue text, and put the pickup label back. |
| "Waiting for a provider" | All providers failed or hit their limits. Fix the sign-in or wait; **Retry now** tries immediately. |
| The model menu says "Could not load models" | The provider's CLI did not answer; check it under Settings → Agents. You can still use "Default model". |
| A merge fails | Use **Fix and merge with agent**, or **Copy** the error and resolve it yourself. |
