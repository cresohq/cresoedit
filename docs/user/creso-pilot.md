# Creso Pilot

Creso Pilot turns GitHub issues into pull requests (or merges) while you do something else. It picks the repository's issues labeled `agent:ready`, runs each one as a normal agent chat in its own Git worktree, and ends with an open pull request or a merge into the base branch. It works for any GitHub repository.

## Requirements

- The GitHub CLI `gh`, installed and signed in. **Settings → Git & GitHub** shows its state and has **Install…** and **Sign in…**.
- A project that is a clone of a GitHub repository with `origin` on GitHub.
- At least one agent CLI (see **Settings → Providers**).

Nothing runs while the Pilot is not playing: no polling, no timers. If you do not use it, turn it off under **Settings → Agents → AI workspace → Creso Pilot** (`ai_workspace.pilot`): that removes it from the app and stops a running Pilot like **Stop**.

## Quick start

1. Label issues that are ready for an agent with `agent:ready`. Write them so a person could implement them without asking, and list open product questions in the issue.
2. Open **Settings → Creso Pilot** (`⌘,`), or press **Settings** in the Pilot view (`⌘⌥P`).
3. Add at least one provider under **Providers**, pick its model, and press **Save**.
4. Press **Play**. The first time in a project, confirm the warning that agents will run without asking.
5. Follow each running issue in its chat ("Pilot #N: …"), or leave. A desktop notification arrives after each issue.

## How an issue is worked on

1. **Pick:** open issues with the pickup label; issues labeled `priority` first, then the oldest. An issue that says `Depends on #N` waits until #N is closed. An issue labeled `platform:linux`, `platform:macos`, or `platform:windows` only runs on that system and shows "Needs Linux", "Needs macOS", or "Needs Windows" elsewhere. If labels require multiple systems, the issue stays queued. CresoEdit 3.8.0 and older do not know `platform:windows` and would start such an issue on macOS or Linux, so update or stop them first.
2. **Prepare:** the issue gets `agent:working`, and the Pilot creates a worktree on a new branch `pilot/<number>-<title>` outside your project folder. Work an earlier run left behind is continued, never overwritten.
3. **Work:** the first available provider runs in full-auto mode. The workflow prompt tells it to follow the project's rules (`AGENTS.md`, `CLAUDE.md`, `CONTRIBUTING`, `README`), implement the issue with tests, run the checks, review its own diff, commit, and push.
4. **Finish:** **Open a PR** (default) keeps the agent's pull request, or opens one if the agent pushed without one. **Merge into the base branch** merges once the checks pass, comments on the issue, and closes it; a merge conflict gets the agent one more turn to resolve it.
5. **Clean up:** the result is recorded, any remaining manual checks are added to the list, and the worktree and local branch are removed. When an issue ends blocked or failed, uncommitted changes and commits stay, and the next run of the issue continues on them.

When the issue was merged but GitHub could not close it, the result says that the issue is still open. When the Pilot cannot read its results, manual tests, or `workflow.md`, the Pilot view shows the reason.

If the agent has a product question, it asks on the issue, sets `agent:blocked`, and the Pilot moves on. An issue that could not be finished gets `agent:failed` with a comment; put the pickup label back to retry it.

## Controls

| Button | Effect |
|---|---|
| **Play** | Starts working through the queue. While waiting for a provider it reads **Retry now**. |
| **Pause** | Finishes the running issues, then stops picking new ones. |
| **Stop** | Stops every running issue and gives it back to the queue. An issue whose agent already worked keeps its worktree, branch, and chat; the next **Play** continues there, also after a restart. |
| **Stop** on one run | Stops only that issue; the others continue. |

A small indicator in the sidebar shows while the Pilot runs or is paused. The Remote Companion has a **Pilot** tab to start, pause, and stop it from your phone.

### After a crash

If CresoEdit ends while issues are running (a crash, a kill, or quitting without **Stop**), they keep the label `agent:working` and are not in the queue. After the next start, the Pilot view lists them under **LEFT BEHIND**. **Put back in queue** replaces `agent:working` with the pickup label, and the next **Play** continues in the kept worktree, branch, and chat. Nothing is put back without your click. On macOS and Linux, the agents of these issues [finish their answer](agents.md#agents-go-on-while-cresoedit-is-closed) also without CresoEdit. If one still works when its issue is continued, the Pilot takes this answer over instead of starting a second agent.

Only issues this copy of CresoEdit was working on are listed. If another machine or chat has labeled the issue `agent:working` again since, or the issue is closed or no longer has that label, **Put back in queue** leaves its labels alone and says why.

## Providers and fallback

Each provider entry has an account, a model, a thinking level, and a **priority** (0 is highest).

- Providers with the same priority share the work; a higher number is only used when every lower one hit its usage limit or is unavailable.
- If a provider fails (usage limit, not signed in, crash, or during merge-conflict resolution), the next one continues **the same issue** in the same worktree and **switches the existing issue chat in place** to its provider, account, model, and thinking level. Earlier replies keep their original provider label, the chat records the switch, and the conversation history plus changed files are handed off to the new provider or account. Switching only the model or thinking level on the same provider and account — or resuming the same entry after waiting for a usage-limit reset — keeps the native CLI session without a history handoff. Manual **Retry** of a failed issue and resuming a stopped or left-behind run switch the existing chat the same way (restoring it first if it was archived, and falling back to a new chat only if the old one is gone or unusable).
- When no provider is available, the Pilot waits for the retry interval (5 minutes by default), or until a reported usage limit resets. It retries right away when you redeem a usage-limit reset for the account it waits on (**Settings → Providers → OpenAI Codex**, **Reset limit**), or when Codex lifts the limit early (checked about every 15 minutes while a run waits on a Codex account).
- In the queue, **Default order ▾** next to an issue picks another provider or model for that issue, and **Default thinking ▾** its thinking level.

## Settings

All Pilot settings are per project. **Settings → Creso Pilot** shows those of the project open in the window, on five pages: **Providers**, **Issues**, **Environment**, **Workflow**, and **Safety**. The **Settings** button in the Pilot view opens the same page. Changes on all pages apply together when you press **Save**; **Cancel** drops them. Unsaved changes are still there when you close Settings and open the page again, until you quit CresoEdit. On Windows, if another window in the same editor process is saving those settings, Pilot waits for the save to finish before reading them.

| Setting | Default | Meaning |
|---|---|---|
| Providers | none | Agent, account, model, thinking level, and priority. Play is disabled without one. |
| Parallel issues | 1 | How many issues run at the same time (1–4). Each gets its own worktree, branch, chat, and slot. |
| Checks one at a time | on | Parallel runs run their builds and tests through `CRESO_PILOT_GATE`, one at a time per computer. |
| Pickup label | `agent:ready` | Issues with this label are worked on. |
| Base branch | repository default | Worktrees start from it; PRs and merges target it. |
| When an issue is done | Open a PR | Or merge into the base branch. |
| Delete remote branch after merge | on | After a merge, delete the issue branch on `origin`. |
| Retry interval | 5 min | How long to wait when no provider is available. |
| Template | detected | Environment variables for a kind of project (Rust, Node / TypeScript, Python, Go, Empty). The Rust template gives each slot its own Cargo build folder. Save your own with **Save as template…**. |
| Environment variables | from the template | `KEY=value` per line; `{project}` is the project folder and `{slot}` the run's slot. `CRESO_PILOT_SLOT` is always set. |
| Workflow prompt | built-in | **Edit in editor** opens `workflow.md`; **Reset to default** deletes it. |
| Desktop notifications | on | Issue done, queue empty, no provider available. Not available on Windows yet. |

## Results and manual tests

The Pilot view lists the running issues, the queue, and the last results (merged, PR open, blocked, failed) with links. **Archive all** hides the results you have seen.

With the built-in workflow, the agent chooses checks for each issue, clicks through the app when useful, and summarizes completed checks in the chat. No type of change automatically adds a **Manual tests** entry. The agent adds one only when a remaining check needs you and explains why. Tick off or remove entries, or use **Open file** to edit `manual-tests.md`.

If you use a custom `workflow.md`, omit the entire `<!-- manual-test -->` … `<!-- /manual-test -->` block when no checks remain.

Pilot data is stored per project in CresoEdit's app data (`pilot/` folder), never in your repository.

## Safety

Pilot runs are full-auto: agents run commands with your user's permissions and push without asking, and in merge mode they change the base branch. Use it only on repositories and issues you trust, and keep **Open a PR** when you want to review first. Runs happen in separate worktrees, so your checkout and open editors are never touched.

## Windows checks

When **Checks one at a time** is enabled, run project-wide checks through the gate in the agent’s shell. In PowerShell use `& $env:CRESO_PILOT_GATE cargo test --workspace`. In Command Prompt use `"%CRESO_PILOT_GATE%" cargo test --workspace`. For Bash scripts, pass Bash as the program, for example `& $env:CRESO_PILOT_GATE bash ./scripts/check.sh`. The gate waits for other slots, then forwards the command’s output and exit status.

## Troubleshooting

| Problem | What to do |
|---|---|
| "GitHub CLI (gh) is not installed / not signed in" | **Settings → Git & GitHub → Install… / Sign in…**, then **Check**. |
| Play is disabled | Add a provider in **Settings → Creso Pilot** and make sure `gh` is signed in. |
| The queue is empty | Check the pickup label, that the issues are open, and that `Depends on #N` issues are closed. |
| An issue is stuck on `agent:working` after a crash | Open the Pilot view and press **Put back in queue** under **LEFT BEHIND**. If it is not listed there, another machine or chat set the label: once nobody works on the issue, put the pickup label back on GitHub. |
| An issue keeps failing | Read the Pilot's comment on the issue and the run's chat, improve the issue text, and put the pickup label back. |
| "Waiting for a provider" | All providers failed or hit their limits. Fix the sign-in or wait; **Retry now** tries at once. |
