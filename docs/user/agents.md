# Agent chats

CresoEdit runs the agent CLIs you already use (Claude Code, Codex, and others) in one chat interface. Agents work in your project folder with your user's permissions; you decide how much they may do without asking. Shortcuts are the macOS ones; on Linux use Ctrl in place of `⌘`.

## Dock and AI workspace

- **Agent dock** (`⌘L`): chats next to your code, on the side opposite the sidebar. Its chat tabs wrap onto several lines or scroll in one row (`agent_chat_tabs_compact`).
- **Full-window AI workspace** (`⌘I`): the agent gets the whole window. Its left rail lists your chats and has the entries **Pull requests**, **Actions**, **Creso Pilot** (`⌘⌥P`), and **Routines**. It can show two chats side by side.
- **Attach the current file or selection** to the chat with `⌘⇧L`.
- Several chats can run at the same time, in one project or across projects.

## Providers and accounts

**Settings → Providers** installs, updates, and turns on or off every agent CLI:

| Provider | CLI | Several accounts |
|---|---|---|
| OpenAI Codex | `codex` | yes |
| Claude Code | `claude-agent-acp` (CresoEdit downloads the adapter) | yes |
| Cursor Agent | `agent` or `cursor-agent` | yes |
| GitHub Copilot | `copilot --acp` | yes |
| Qwen Code | `qwen --acp` | yes |
| xAI Grok Build | `grok agent stdio` | yes |
| Google Antigravity | `agy` | through browser sign-in |
| OpenCode | `opencode acp` | no |
| Pi | `pi-acp` + `pi` | no |

- Expand a provider to sign in, add accounts (isolated profiles), update it, and see where it is installed. **Update All** updates every CLI. **Install** first shows what will run and asks you to confirm (for example "Install GitHub Copilot?").
- CresoEdit checks the CLIs the first time you use an agent feature and every four hours after that; nothing runs at startup if you do not use agents.
- Claude Code can run on an Anthropic API key stored in **Settings → Providers**. The key is kept in a private credential file, never in `config.toml`, and is not sent to SSH hosts. A chat can switch between the account sign-in and the key from the account menu at the top of the chat.
- **Local models** under **Settings → Providers** sets up Ollama.
- Switch the provider or account of a chat from its header and keep the same tab: the next message carries recent history, and the new agent also learns which files the chat already changed (`handoff_changed_files`).

## Writing messages

- `Enter` sends, `Shift+Enter` starts a new line. While the agent works, `⌘Enter` steers your message into the running turn; a plain send queues it.
- `@` opens a menu of project files and folders (`agent_file_mentions`). Paste or attach images.
- `/` inserts a saved **skill** (reusable prompt text, managed under **Settings → Skills** or `>Skills` in Quick Open) or runs an agent command such as Claude Code's `/compact` or Codex `/review`.
- **Planned messages:** the clock in the message box sends a message at a time you pick, for example after a usage limit resets. Planned messages are sent while CresoEdit runs, even with the project's window closed, and survive a restart (`planned_messages_enabled`).
- **Continue after usage limit:** a chat that hit its usage limit sends `continue` on its own when the limit resets (`continue_after_usage_limit`).
- **Dictation:** the microphone in the message box (see the `speech-input` topic).
- The chat header also switches the model, thinking level (reasoning effort), and mode the provider offers (for Claude Code, its mode is set by the approval menu; see Approvals).

## Approvals

Each chat has an approval mode:

| Mode | What the agent may do |
|---|---|
| **Ask** | Asks before commands, edits, and other tool calls. |
| **Auto** | Allows safe workspace actions and asks for risky ones. |
| **Full Auto** | Runs everything without asking. Creso Pilot and routine runs always use it. |

The approval mode applies to every chat of the project and is remembered per project.

**Claude Code chats** have only this one permission control; Claude's own mode menu is hidden. Claude Code's mode follows the approval mode: **Ask** runs Claude in its Manual mode, so it asks before file edits and commands; **Auto** runs Claude's own Auto mode, which decides on its own and still asks CresoEdit for anything risky; **Full Auto** runs Claude with Bypass permissions. When Claude does not offer Auto or Bypass permissions (for example Auto with a model that does not support it), it runs in Manual mode and CresoEdit answers its permission requests by the approval mode. Delegated Claude subagents follow the same approval mode.

**Plan** in the same menu switches a Claude chat to plan mode: Claude plans before it changes files, and the button shows **Plan**. Choose **Plan** again or an approval mode to leave it. When Claude leaves plan mode after you approve its plan, or switches its mode on its own (for example after **allow all edits** in a permission prompt), CresoEdit puts it back into the mode the approval mode names, so a chat never runs with more permissions than its approval menu shows.

Permission and plan requests appear in the chat; you can also answer them from your phone with the Remote Companion. In the Companion, a Claude chat's options sheet shows the same control as **Permissions** (Ask, Auto, Full Auto, Plan); raising it above the project's approval mode from the phone needs **Allow remote approvals** (Settings → Remote).

## Reviewing what an agent changed

- The **Changed files** bar above the message box lists every file the chat edited, with live `+added / −removed` counts. Click a file to open its diff.
- **Undo changes** on an agent message reverts the file edits of that one reply with a three-way merge, so your own later edits stay. Conflicting files are listed with **Open Local History**. This needs Local History (see the `local-history` topic).
- Codex chats can also be rewound to an earlier message.

## Background work and wake-ups

When Claude schedules a wake-up or starts background work, its chat keeps running and shows when it wakes up or what still runs. The wake-up time is the one Claude names for its wake-up, shown in your local time. **Stop** next to the wake-up time cancels it. Switching projects does not end that work.

## Subagents and delegation

Agents can start their own subagents; each shows as a card in the chat with its role, task, status, tool calls, and answer. With **Settings → Agents → Delegation** you can also allow a chat's agent to hand subtasks to *other* agents you choose (another provider, account, or model, tagged with roles like `fast` or `review`):

1. Turn on **Let chats delegate to other agents** and add the allowed agents. Set **Parallel subagents** (default 2, at most 4) and the **Time limit** (default 15 minutes).
2. In a chat, click **Delegation off** in the header to switch it on.

Delegated runs work in the same folder with the chat's approval mode, ask for permission in the chat, cannot delegate further, and stop when the chat's turn stops. Everything is off by default.

## MCP servers

- **CresoEdit's own server** (`cresoedit`, on by default under **Settings → MCP Servers**) gives new chats read-only tools: `list_active_agents` (other chats working in the same repository), `get_editor_state` (open file, cursor, selection, tabs), `get_diagnostics` (editor errors and warnings), and `search_docs` / `get_doc` (this documentation). These tools are approved automatically.
- **Your own servers:** **Settings → MCP Servers → Add server** with a name, a command (like `npx @modelcontextprotocol/server-postgres`), arguments, environment variables, and secret variables (stored outside `config.toml`), for all projects or one project. New chats get the enabled servers.
- **Extensions** can add MCP servers too; turn each one on under **Settings → Extensions**.
- MCP tool calls show in the chat as "Server · tool" with their arguments and result.

## Other agent features

- **AI commit messages** in the Git panel, written by the agent set in `commit_message_agent`.
- **Edit with Agent** (`⌘⇧I`) for inline edits of a selection.
- **Pull request reviews** and **Fix and merge with agent** (see the `git-and-github` topic).
- **Creso Pilot** turns GitHub issues into pull requests (see the `creso-pilot` topic); **Routines** run prompts on a schedule (see the `routines-and-tasks` topic).
- **Archive** finished chats; archived chats can be searched and restored.
- **Message times** next to each message's author: only the time for today, otherwise **Yesterday** or the date. Turn them off under **Settings → Agents → Chat → Message times** (`agent_message_times`). Messages saved before this feature have no time.
