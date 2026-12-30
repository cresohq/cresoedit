# Working on GitHub issues

Section 7 of [AGENTS.md](../AGENTS.md), for agents that write or implement an issue, in a chat or unattended (Creso Pilot). The section numbers continue those of `AGENTS.md`; §1–§6 are there.

## 7.1 Issues
- Unattended work starts only from an open issue in `cresohq/cresoedit` with the `agent:ready` label (in a chat, the user's request is enough). The user writes the issue or asks an agent to write it from the [agent task template](../.github/ISSUE_TEMPLATE/agent-task.md).
- **Issues of our extensions** (Color Picker, GitHub Stars, Hex Editor, Image Editor, Joplin, PDF Viewer, Tables) belong in [`cresohq/cresoedit-extensions`](https://github.com/cresohq/cresoedit-extensions/issues), those of the SDK and the extension system here. A change in both takes one issue and one pull request in each repository, which link to each other. Unattended runs change only the repository they were started in: leave the other part as an issue there.
- **Platform label.** An issue labeled `platform:linux`, `platform:macos`, or `platform:windows` must be implemented, checked (`./scripts/check.sh`), and tested in the app on a machine that runs that operating system, by an agent running on that machine itself: not through SSH, a VM, or cross-compilation from another machine. Windows is the one exception for VMs: a local Windows 11 x64 guest counts as a Windows machine when the agent runs inside the guest. A guest cannot show GPU drawing, DPI scaling, several monitors, keyboard layouts and IME, microphone, or audible sound: list such checks as remaining manual tests (§7.3) instead of calling them verified. On any other machine, do not start it: leave the labels as they are and tell the user (Creso Pilot skips it there). Add the label when writing an issue whose acceptance criteria need that OS to build, run, or verify the change.
- **Decide technical questions yourself** (§3.3). **Do not guess on product questions** (scope, naming, defaults the issue does not settle, UI that users will see in a way the issue does not describe). Ask them in an issue comment, replace `agent:ready` with `agent:blocked`, and stop.

**Writing an issue.** When the user asks to turn something into an issue (in any chat, or with `/issue`), or you find out-of-scope work during a task:
1. Search open and closed issues (`gh issue list --state all --search "<keywords>"`). Comment on or update an existing issue instead of opening a duplicate.
2. Read the code involved so the issue names the real files, the current behavior, and the constraints. Do not implement anything.
3. One issue is one feature the user notices, with all its parts as acceptance criteria. Do not split by layer or step (protocol, backend, view, saving, publishing): every issue costs its own `check.sh` run, review, and merge, and every split adds a dependency and merge conflicts. Size is not a reason to split: an agent run takes minutes, not hours. Split only into separate features that each make sense to a user on their own, and write `Depends on #N` where the order matters.
4. Fill in every section of the template and create the issue with `gh issue create --title … --body-file …`. Product decisions the user has not made go under **Open questions**; do not answer them yourself.
5. Add one type label: `bug`, `enhancement`, `performance`, or `documentation`, plus a platform label when the work needs a specific OS (see above). When the user asked for the issue and **Open questions** says `None.`, also add `agent:ready`, unless the user says not to. With open questions, or for out-of-scope issues you open yourself during a task, leave it off.
6. Reply with the issue link and the open questions, if any.

## 7.2 Workflow per issue
1. Replace `agent:ready` with `agent:working`. Create a branch `agent/<issue-number>-<short-slug>` from the latest `origin/main` in a git worktree, with `CARGO_TARGET_DIR` pointing at the main checkout's `target/` (§6.2).
2. Post a short plan as an issue comment: files and modules, approach, settings, expected performance impact.
3. Implement it with tests (§4), a changelog entry, and the matching `docs/user/` update (§5). Stay inside the issue's scope; open a new issue (without `agent:ready`) for anything else you find. Check your work with `./scripts/check.sh --changed` (§5) until it passes.
4. Review your own diff against `origin/main` with a fresh reviewer (the `code-review` skill or a separate review agent). Fix every confirmed finding and run `./scripts/check.sh --changed` again.
5. Commit, then run the full `./scripts/check.sh` **once** (for a small change `--small` instead, §5) until it ends with `CHECKS PASSED.` (fix failures, commit, and rerun). Do not run the full check before the review: it would only have to run again. A branch made from `main` has no "other agent's" failures: if `main` itself is red, comment on the issue, label it `agent:blocked`, and stop.
6. Open a PR titled like a commit and starting with `Closes #<issue>`. The body covers what changed, new settings and their defaults, performance numbers (§3.3), risk, what you verified, and any remaining manual checks (§7.3).
7. Do not wait for CI. The macOS jobs of all pull requests share one Mac and wait for each other, so the local `./scripts/check.sh` on the final, fully committed branch is the merge gate. CI still runs on the PR for information: if a job has already failed when you look, fix it. Then merge (§7.3).
8. Afterwards, remove the worktree and the local branch. The next issue starts from the new `origin/main`.
9. **Thank outside reporters:** when the issue was opened by someone other than the maintainer (`bwfront`) or a bot, post a short, friendly English comment on the issue once the PR is merged: thank them by `@<login>`, say in one sentence what changed, link the PR, and say it ships with the next release. Skip it when the PR was handed over unmerged.

Never push to `main` directly in autonomous mode, and never sign, release, or publish builds (§6.1). Test builds are fine and expected (§7.3).

## 7.3 Merge or hand over
**Merge it yourself** (`gh pr merge --squash --delete-branch`) when all of these hold: `check.sh` (for a small change `--small`, §5) passed locally on the final commit with no uncommitted changes, no CI job has failed (pending jobs do not block), the review left no open findings, and your own test in the app (below) found nothing open. A remaining human check alone does not block merging. Exception: Creso Pilot set to "Open a pull request" never merges (its prompt says so); in its "Merge into the base branch" mode CresoEdit merges for you.

**Test it yourself first.** Before you merge or hand anything over, build the app (§6.1), start it with a throwaway config, and walk through the steps a person would: drive it with the `run` skill or computer use, take screenshots, and compare against `main` where behavior should be unchanged. Fix what you find. Write in the PR which steps you checked yourself and how.

**Manual test notes.** Decide for each issue whether any meaningful uncertainty remains after your own checks. No category of change automatically requires user testing. Complete any checks an agent can perform, including clicking through the app. Record completed checks in the verification summary. Never ask the user to repeat them.

Only if a remaining check genuinely requires a person, explain why and list the remaining steps, expected behavior, and signs of regression in the PR's **Manual test** section and Pilot's manual test block. Add `needs-manual-test` to the PR in that case, even if merged. Otherwise omit both sections and the label.

**Hand over without merging** only when a gate above fails and you cannot fix it, or the issue says not to merge. Leave the PR open and say why in the PR. Apply the same manual test rule above.

If `main` moved after your full check (for example because another agent merged in parallel), rebase onto it before merging. If the new commits on `main` contain no code (§5) and the rebase has no conflicts, merge without another check. Otherwise, without conflicts, `./scripts/check.sh --changed` on the rebased branch is enough: it rebuilds and tests your packages and everything that depends on them against the new `main`, and the source checks (size ratchets, audits) always cover the whole repository. After resolving conflicts, run the full `check.sh` again. Push, then merge.
