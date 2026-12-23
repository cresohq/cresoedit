# Pull requests and Creso Pilot

CresoEdit works with GitHub in two places of the fullscreen AI workspace (⌘I). Both entries sit at the top of the left rail, above your chats:

- **Pull requests** lists the repository's open pull requests. You can review, comment, merge, and check them out, or hand them to an agent.
- **Creso Pilot** works through the repository's agent-ready issues on its own, one at a time, while you do something else.

Both are free when you do not use them. Nothing runs until you open the view, and nothing polls in the background.

## Requirements

Everything goes through the [GitHub CLI](https://cli.github.com) (`gh`). CresoEdit has no GitHub API client of its own.

- **Settings → Git & GitHub** shows whether `gh` is installed and signed in.
- **Install…** runs `brew install gh` in the built-in terminal. Without Homebrew it opens the download page.
- **Sign in…** runs `gh auth login` in the built-in terminal. Follow the prompts there, then press **Check**.
- The project must be a Git clone of a GitHub repository with `origin` pointing at GitHub.

For the Pilot and for agent reviews you also need at least one agent CLI (Codex, Claude Code, Cursor, …). Install it under **Settings → Providers**.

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

When the agent's turn ends, its findings are posted to the pull request as one review comment. The comment starts with "🤖 Agent review" and names the agent, so nobody mistakes it for a person's review. Turn this off under **Settings → Git & GitHub → Post agent reviews to GitHub**; the findings then stay in the chat.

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
2. Open **Settings → Creso Pilot** (⌘,), or press **Settings** in the Pilot view.
3. Add at least one provider under **Providers** and pick its model. Press **Save**.
4. Press **Play**. The first time in a project, a warning explains that agents will run without asking; confirm it.
5. Follow each running issue in its chat ("Pilot #N: …"), or leave. You get a desktop notification after each issue.
6. Optional: raise **Parallel issues** in the settings to work on up to four issues at the same time (see [Several issues at once](#several-issues-at-once)).

### How an issue is worked on

1. **Pick.** The Pilot loads the open issues with the pickup label. Issues labeled `priority` go first, then the oldest. An issue that says `Depends on #N` waits until #N is closed.
   - **Platform labels.** An issue labeled `platform:linux` is only picked up by a Pilot running on Linux, `platform:macos` only on macOS, and `platform:windows` only on Windows. On another system it stays in the queue, greyed out with "Needs Linux", "Needs macOS", or "Needs Windows". The Pilot never starts it, does not retry it, and leaves its labels alone, so the Pilot on the right machine can still take it. An issue with several of these labels needs all of those systems, so no Pilot starts it. Issues without a `platform:` label run everywhere. This works in every project; only these three label names count. CresoEdit 3.8.0 and older do not know `platform:windows` and start such an issue on macOS and Linux too: update or stop every older Pilot that watches the project before you give a `platform:windows` issue the pickup label.
2. **Prepare.**
   - The issue gets the `agent:working` label instead of the pickup label.
   - The Pilot fetches the base branch and creates a worktree on a new branch `pilot/<number>-<title>`, outside your project folder.
   - Work an earlier run left is never overwritten: when the issue's worktree still holds uncommitted changes or commits that are not on the base branch, or its local `pilot/<number>-…` branch has such commits, the Pilot continues on that work instead (see **Stop** below). A leftover worktree or branch without any work is replaced.
3. **Work.** The first provider of the list runs as a normal agent chat in that worktree, in full-auto mode: commands, edits, and pushes need no approval. The workflow prompt tells it to:
   - read the project's rules,
   - implement the issue with tests and run the checks,
   - review its own diff and fix what it finds,
   - commit and push,
   - open a PR (or let the Pilot merge),
   - finish with a short report.
4. **Finish.**
   - **Open a PR** (default): the agent's PR is kept. If the agent pushed commits but opened no PR, the Pilot opens it.
   - **Merge into the base branch**: once the agent reports passing checks, the Pilot merges the base branch into the issue branch, pushes the result to the base branch, comments on the issue, and closes it. If the merge conflicts (usually because another run merged first), the agent gets one more turn in its chat to rebase onto the latest base branch, resolve the conflict, and run the checks again; then the Pilot merges again. A second conflict marks the issue failed. With **Delete remote branch after merge** on (the default), the Pilot then also deletes the issue branch on `origin`; if that fails, the issue still counts as merged and the result names the leftover branch.
5. **Clean up.** The worktree and the local issue branch are removed, the result is recorded, the agent's manual test notes are added to the list, and the next issue starts.

If the agent has a product question, it comments on the issue, sets `agent:blocked`, and the Pilot moves on. An issue that could not be finished gets `agent:failed` and a comment with the reason, so it is not picked again. To retry it, put the pickup label back.

### Controls

| Button | Effect |
|---|---|
| **Play** | Starts working through the queue. While waiting for a provider it reads **Retry now**. |
| **Pause** | Finishes the running issues, then stops picking new ones. |
| **Stop** | Stops every running issue: cancels its agent and gives the issue back to the queue (pickup label restored). An issue whose agent already worked (also one waiting for a usage limit to reset) keeps its worktree, branch, and chat, and the next **Play** continues there, also after CresoEdit was restarted. Only an issue whose agent never started has its worktree removed. An issue that is being prepared or finished shows **Stopping…** and waits for that step first. A finished PR is never undone. |
| **Stop** on a run | Stops only that issue in the same way; the other runs continue and the free slot picks the next issue. The stopped issue stays in the queue marked "stopped · next Play" and is not picked again until the next Play after the Pilot was stopped or paused. If only stopped issues are left and nothing else runs, the Pilot stops as with an empty queue. |

Stopping a Pilot chat by hand in the agent panel stops that issue like its **Stop** button; the other runs continue.

A stopped issue is marked **retry** in the queue and taken first. On the next **Play**, the agent continues the stopped chat (or, while none was working, a chat that waited for a usage limit) when that chat's provider is the one picked; otherwise a new chat starts in the kept worktree and is told to keep the work there. Pausing while an issue waits for a provider keeps it the same way.

**After a crash.** Issues that were running when CresoEdit ended (a crash, a kill, or quitting without **Stop**) keep `agent:working`, so the queue leaves them out. The next start lists them under **LEFT BEHIND** in the Pilot view, without asking GitHub. **Put back in queue** first checks on GitHub that the label is still the one this run set: if it was removed, or removed and set again by another machine or a chat, nothing is changed and the view says why. Otherwise the pickup label replaces it, and the next **Play** continues like after **Stop**. An issue you label for pickup by hand leaves the list by itself. A second CresoEdit that is still running (for example a development build next to the installed app) keeps its own issues; they are never listed as left behind.

A small indicator in the sidebar shows while the Pilot runs or is paused, with the number of running issues. Click it to open the Pilot view.

### Several issues at once

**Parallel issues** (1–4, default 1) sets how many issues the Pilot works on at the same time. Each running issue has its own worktree, branch, chat, and **slot** (1 to 4). A run keeps its slot until it ends, and a new run takes the lowest free slot, so slot folders are reused and stay warm.

- **Picking.** When a slot is free, the Pilot loads the queue and starts the next ready issues. An issue that `Depends on #N` a running issue waits until #N is closed. If a slot stays free while other issues run (the queue could not be loaded or had too few ready issues), the Pilot looks again every retry interval.
- **Finishing one at a time.** Runs work side by side, but only one run at a time merges or pushes its result. The others wait for their turn ("Waiting to finish"), so two runs never push to the base branch at once.
- **Conflicts.** A run whose merge conflicts with work another run merged first resolves it in its own chat (see [How an issue is worked on](#how-an-issue-is-worked-on)). If its provider fails or hits a usage limit meanwhile, the next provider continues the conflict resolution. Once resolved, it merges before runs that are still waiting.
- **Build folders.** Each run gets `CRESO_PILOT_SLOT` (its slot number) and `{slot}` in environment variables. Tools that lock a shared build folder, such as Cargo, need one folder per slot, or parallel runs wait for each other's builds. The **Rust** template does this for you; see [Templates](#templates).
- **Checks one at a time** (on by default). Parallel runs that build and test at the same time overload the computer, and tests with time limits then fail for no reason. Each run gets `CRESO_PILOT_GATE`, the path of a small script, and its first prompt tells the agent to run builds and checks through it: `"$CRESO_PILOT_GATE" ./scripts/check.sh`. The script waits until no other run on this computer is checking (in any project), then runs the command with its normal output and exit code; while it waits it prints which slot is checking. The lock is released when the command ends, also when it crashes or is killed. Agents keep working side by side; only their checks take turns. Turn it off in the settings if your checks are light.
- **Usage.** Parallel runs use a provider's usage limit faster. A limit that one run hits counts for every run of the project until it resets.

### Providers and fallback

Each entry in the provider list has an account, a model, a thinking level, and a **priority**:
- **Account:** "Active account" follows the account selected for the provider under Settings → Providers; or pick a fixed profile.
- **Model:** the menu lists what the provider's CLI reports, fetched automatically when the settings open.
- **Thinking:** the thinking levels (reasoning effort) the provider's CLI reports for that model. "Default thinking" keeps the level you last used in this project's chats with that provider.

- **Priority** (0 = highest) decides which providers are used. Providers with the same number are used side by side: a new run takes the one with the fewest running issues, and on a tie the one higher in the list. A provider with a higher number is used only when every provider with a lower number has hit its usage limit or is unavailable.
  - Example: Claude 0, Codex 0 → with two parallel issues, one runs on Claude and one on Codex.
  - Example: Claude 0, Codex 1 → every issue runs on Claude until Claude hits its usage limit; then Codex takes over until Claude's limit resets.
  - Lists from before priorities existed keep their order: the first entry gets 0, the second 1, and so on. A newly added provider gets the next higher number, so it is a pure fallback; give it the same number as another provider to share the work.
  - The list is shown in priority order. Changing a number moves the provider into that group; the ↑/↓ arrows reorder providers with the same priority, which decides who goes first on a tie.
- If a provider fails (usage limit, not signed in, crash, protocol error), the next provider continues **the same issue** in the same worktree. It is told what happened and to keep the work done so far.
- If no provider is available, the Pilot waits and tries again after the retry interval (5 minutes by default). When a provider reported when its usage limit resets, the Pilot waits until then instead.
- From the queue you can give a single issue a different provider or model (**Default order ▾** next to the issue). That provider is tried first for that issue, whatever its priority.
- Next to it, **Default thinking ▾** sets a thinking level for that one issue, alone or together with a provider. It wins over the provider's own level, for every provider that offers it, including on fallback and retry. Order: issue level → provider level → the project's last-used level.

### Settings

All settings are per project. Open them under **Settings → Creso Pilot** or with **Settings** in the Pilot view. Changes apply when you press **Save**.

| Setting | Default | Meaning |
|---|---|---|
| Providers | none | Order, agent, account, model, thinking level (default: "Default thinking"), and priority. Play is disabled until there is one. |
| Parallel issues | 1 | How many issues run at the same time (1–4). |
| Checks one at a time | on | Runs build and test through `CRESO_PILOT_GATE`, one at a time per computer; see [Several issues at once](#several-issues-at-once). |
| Pickup label | `agent:ready` | Issues with this label are worked on. Pick it from the repository's labels (with their open-issue counts) or type a new name. The label chip in the queue header opens the same picker. |
| Base branch | repository default | Worktrees start from it; PRs and merges target it. |
| When an issue is done | Open a PR | Or: merge into the base branch. |
| Delete remote branch after merge | on | After merging into the base branch, deletes the issue branch on `origin`. A failed run keeps it for a retry; **Open a PR** never deletes it. |
| Retry interval | 5 min | Wait when no provider is available. |
| Template | detected | Fills the environment variables; see [Templates](#templates). |
| Environment variables | from the template | `KEY=value` per line, set for every agent run. `{project}` is the project folder and `{slot}` the run's slot (1–4), e.g. `CARGO_TARGET_DIR={project}/target/pilot-{slot}`. `CRESO_PILOT_SLOT` is always set to the slot. |
| Workflow prompt | built-in | See below. |
| Desktop notifications | on | Issue done, queue empty, no provider available. |
| Full-auto confirmation | not given | Asked before the first Play; **Revoke** to be asked again. |

### Templates

A template is a set of environment variables for a kind of project. Pick one under **Template** in the Pilot settings; it fills the environment variables, where you can still edit them.

| Template | Sets | Why |
|---|---|---|
| Rust | `CARGO_TARGET_DIR={project}/target/pilot-{slot}` | Cargo locks its build folder: one folder per slot lets parallel runs build at the same time and keeps each slot's build cache between issues. Each slot folder can take several GB. |
| Node / TypeScript | nothing | `node_modules` lives in each worktree. |
| Python | nothing | Virtual environments live in each worktree. |
| Go | nothing | Go's build cache handles parallel builds. |
| Empty | nothing | |

- **First open.** When a project's Pilot settings are created, the template is chosen from the project folder (`Cargo.toml` → Rust, `go.mod` → Go, `pyproject.toml`/`requirements.txt`/`setup.py` → Python, `package.json` → Node / TypeScript). After that only you change it.
- **Your own templates.** Edit the variables and the template shows as "Rust (modified)". **Save as template…** stores them under a new name; your templates are available in every project. Your own templates can be updated, renamed, and deleted; the built-in ones cannot be changed.
- **Updates.** As long as you have not edited the variables a template set, the project follows that template: when CresoEdit ships a better built-in template, or you update your own, the project picks it up the next time the Pilot settings load. Edited variables are never touched.
- **Existing projects.** A project without variables gets the detected template once. A project that still has the old recommendation `CARGO_TARGET_DIR={project}/target` switches to the Rust template; its first run after the switch builds from scratch once.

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
| `resume.json` | Stopped and retried issues that continue their earlier run on the next Play (chat and reason). |
| `active-runs/` | The issues each running CresoEdit works on, with a lock file per process. A record whose process ended names the issues left behind. |
| `worktrees/`, `pr-worktrees/` | Temporary worktrees of running issues and of "Fix and merge" chats. |

Your own templates are shared by all projects, in `templates.json` directly in the `pilot/` folder. So are the checks gate script (`creso-pilot-gate`) and its lock file (`checks.lock`).

### Remote Companion

The Companion has a **Pilot** tab per workspace. It shows:
- the Pilot's state,
- every running issue with its step, slot, agent, and elapsed time, plus **Open chat** and **Stop** for that issue,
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
| "GitHub CLI (gh) is not installed / not signed in" | Settings → Git & GitHub → Install… / Sign in…, then Check. |
| Play is disabled | Add a provider in **Settings → Creso Pilot**; make sure `gh` is signed in. |
| The queue is empty | Check the pickup label, that the issues are open, and that `Depends on #N` issues are closed. |
| An issue shows "Needs Linux" / "Needs macOS" / "Needs Windows" | It carries a `platform:` label for another system. Run the Pilot on that system, or remove the label if the issue does not need it. |
| An issue keeps failing | Read the Pilot's comment on the issue and the run's chat, fix the issue text, and put the pickup label back. |
| "Waiting for a provider" | All providers failed or hit their limits. Fix the sign-in or wait; **Retry now** tries immediately. |
| The model menu says "Could not load models" | The provider's CLI did not answer; check it under Settings → Providers. You can still use "Default model". |
| A merge fails | Use **Fix and merge with agent**, or **Copy** the error and resolve it yourself. |
