---
name: issue
description: Turn the current discussion, a bug, or a feature idea into a GitHub issue for cresohq/cresoedit that an autonomous agent can implement. Use when the user says "mach daraus ein Issue", "create an issue", or /issue.
---

Write the issue exactly as described in `docs/issue-work.md` §7.1 ("Writing an issue"), using `.github/ISSUE_TEMPLATE/agent-task.md`.

- Take the topic from the arguments, or from the conversation if there are none.
- Do not implement anything.
- Add `agent:ready` when there are no open questions, unless the user said not to.
- Finish with the issue link and any open questions for the user.
