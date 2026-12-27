---
name: work-issue
description: Implement a GitHub issue of cresohq/cresoedit end to end (branch, plan, code, checks, review, PR, merge or hand over). Use when the user says "bearbeite Issue #N", "work on #N", or /work-issue N.
---

Implement the issue given in the arguments exactly as described in `docs/issue-work.md` (§7.1–§7.3; read it completely), together with the quality rules in `AGENTS.md` §1–§6.

1. Read the issue with `gh issue view <N> --comments`. If it has a `platform:` label (for example `platform:linux`) and this machine runs another OS (`uname -s`; Git Bash on Windows prints `MINGW64_NT…`), stop and tell the user: it must be done on that platform (§7.1), not through SSH from here. A Windows 11 guest counts when you run inside it. If **Open questions** is not `None.`, ask the user those questions before writing code.
2. Follow §7.2 step by step: label, worktree branch from `origin/main` with the shared `target/`, plan comment, implementation with tests, changelog (crediting an outside reporter, AGENTS.md §5 item 3), and `docs/user/` update checked with `./scripts/check.sh --changed`, fresh review of the diff (the `code-review` skill), then the full `./scripts/check.sh` once on the committed result (`--small` instead for a small change, AGENTS.md §5), PR, CI.
3. Merge per §7.3 (hand over only when a gate fails). Finish with the PR link, the render counts, and the manual test steps for the user to try on `main`.
