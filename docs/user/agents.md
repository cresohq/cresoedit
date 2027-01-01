# Agent chats

CresoEdit runs the agent CLIs you already use (Claude Code, Codex, and others) in one chat interface. Agents work in your project folder with your user's permissions; you decide how much they may do without asking. Shortcuts are the macOS ones; on Linux and Windows use Ctrl in place of `⌘`.

## Agent and Editor

- **Agent dock** (`⌘L`): chats next to your code, on the side opposite the sidebar. Its top row has a **+** button per provider that starts a chat, and on the right Creso Pilot, the archive, the provider settings, and **×** to hide the dock. In a narrow dock, the **+** buttons move below that row. Its chat tabs wrap onto several lines or scroll in one row (`agent_chat_tabs_compact`).
- **Agent** (`⌘I`): the conversation is in the middle of the window instead of the code. The chat list sits opposite the file sidebar. Drag its inner edge to change its width. The chat sidebar has the entries **Pull requests**, **Actions**, **Creso Pilot** (`⌘⌥P`), and **Routines**, then your chats, and at the bottom the **Archive**, which opens with a click. The **+** beside **Chats** starts a chat with the agent of the last chat you started in the project (chats of Creso Pilot and routines do not count), or with your default agent when there is none. Its tooltip names the agent. To pick another one, use the buttons at the top. Turn off entries you do not use under **Settings → Agents → Agent view**; **Chat width** there sets how wide a chat gets. Collapse the sidebar with `⌘L` or the button above the list. Hover over the edge where the list was to peek at it. When collapsed, your open chats then show as a row of tabs above the chat (`ai_workspace.chat_tabs`). It can show two chats side by side.
- **Agent | Editor** and **All projects** are at the top of the chat list and of the dock, always at the same place. Switching keeps the project and the chat. **All projects** (`⌘⇧P`) lists the chats of every project, see [All projects](getting-started.md#all-projects).
- **Attach the current file or selection** to the chat with `⌘⇧L`, or drag files and tabs onto the message box. Attached items appear above the message; click one to remove it.
- Several chats can run at the same time, in one project or across projects.
- **Several windows and several running editors show the same chats.** What you do in one appears in the others.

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
- On Windows, CresoEdit finds agent CLIs only as `.exe` files. **Install** for Claude Code puts the adapter and its bundled `claude.exe` in `~/.local/share/claude-agent-acp` and runs it from there. For Codex, Antigravity, and Grok Build it runs the official PowerShell installer. CresoEdit cannot install the other CLIs on Windows: install a version with an `.exe` yourself and restart CresoEdit.
- CresoEdit checks the CLIs the first time you use an agent feature and every four hours after that, and installs newer versions on its own (`auto_update_agent_clis`, see the `updates` topic); nothing runs at startup if you do not use agents.
- Agents find your installed tools like in a terminal: Homebrew, `~/.local/bin`, `~/.cargo/bin`, and similar folders come before the tools of the operating system, also when CresoEdit was started from the Dock. Folders you set in `PATH` yourself keep their order.
- Claude Code can run on an Anthropic API key stored in **Settings → Providers**. The key is kept in a private credential file, never in `config.toml`, and is not sent to SSH hosts. A chat can switch between the account sign-in and the key from the account menu at the top of the chat.
- **Local models** under **Settings → Providers** sets up Ollama. Claude Code chats on Ollama do not use your Anthropic sign-in and API key, nor the addresses, keys, custom headers, and models in Claude Code's own settings. Background tasks and subagents use the model of the chat, also when a subagent's definition names another one. After you pick another model, Claude Code starts again with your next message (once the running turn and its background tasks have finished).
- **Custom servers** under **Settings → Providers** run chats on your own OpenAI-compatible server, such as LM Studio, llama.cpp, Unsloth, or vLLM (see Custom servers below).
- **Usage-limit resets (Codex):** OpenAI sometimes gives Codex accounts free resets of their usage limit (for example as a gift or through referrals). Expand **OpenAI Codex** in **Settings → Providers**: an account with resets shows how many it has (for example "2 resets available") and when the first one expires. **Reset limit** asks you to confirm, then redeems one reset for that account only. Chats waiting on that account's limit continue right away, and so does a Creso Pilot run waiting for it. If the account has not hit a limit, nothing is used ("No limit to reset right now"). Resets are never redeemed automatically. Claude Code has no such option in CresoEdit: its free resets exist only on claude.ai and in Claude Desktop.
- Switch the provider or account of a chat from its header and keep the same tab: the next message carries recent history, and the new agent also learns which files the chat already changed (`handoff_changed_files`). Both switches wait until the current turn finishes and no approval is pending. Earlier replies keep the name of the agent that wrote them; replies saved by older CresoEdit versions show the chat's provider until its first switch. The Remote Companion offers the same controls.

## Custom servers

Run chats on models you serve yourself, on this computer or in your network. CresoEdit does not run models: start the server first.

1. In **Settings → Providers → Custom servers**, click **+ LM Studio**, **+ llama.cpp**, or **+ Other server**. The first two fill in the server's default address (`http://127.0.0.1:1234/v1` and `http://127.0.0.1:8080/v1`). `/v1` is added when the address has no path.
2. Enter an API key if the server asks for one, and click **Save server**. The row then shows the server's models and the agents that can use it, or why it cannot be used. **Check again** repeats the check, **Edit** changes or removes the server. You can add several.
3. In a chat of a supported agent, pick the server from the account menu at the top. The model picker lists the server's models.

| Agent | Works with |
|---|---|
| OpenCode, GitHub Copilot, Qwen Code | Servers with the chat completions API (`/v1/chat/completions`), which is practically every one |
| Codex | Servers that also have the Responses API (`/v1/responses`), such as current versions of LM Studio, llama.cpp, Unsloth, and vLLM. Without it, the server is not offered in Codex chats. |
| Claude Code | Servers that also have the Anthropic Messages API (`/v1/messages`), such as LM Studio 0.4.1 or newer, llama.cpp, and vLLM. Without it, the server is not offered in Claude Code chats, and a chat already on it stays there with a notice instead of moving to another account. |
| Pi | Not from CresoEdit: Pi reads servers from its own `models.json` |
| Cursor, Antigravity, Grok | Not available |

- **Model:** the model has to support tool calls, or the agent cannot read or change files (llama.cpp may need `--jinja` for that).
- **Context size:** agents send long instructions. Give the model a context of at least 32,000 tokens (llama.cpp: `-c 32768`; LM Studio: **Context Length** when loading the model). CresoEdit tells the agent the size when the server reports it.
- **Claude Code:** its instructions alone take more than 10,000 tokens, so 64,000 or more work better. When the server does not report the size (LM Studio does not), Claude Code cannot tell when the context is full: send `/compact` or start a new chat before that. Background tasks and subagents use the model of the chat, also when a subagent's definition names another one. After you pick another model, the agent starts again with your next message (once the running turn and its background tasks have finished). Your Anthropic sign-in and API key, and the addresses, keys, and custom headers in Claude Code's own settings, are not used in these chats. With llama.cpp, the answer of a model that thinks first can appear twice: llama.cpp ends the thinking block late, and Claude Code's adapter then sends the text again.
- **Codex and chat templates:** some models refuse the system messages Codex sends during a chat, for example Qwen3.5 on llama.cpp ("System message must be at the beginning" in the server's log). The chat then says that the server could not answer. Pick another model, or use one of the other agents with it.
- **API key:** kept in a private credential file, never in `config.toml` or `agents.json`, and deleted with the server. The agent gets it through its environment.
- The agents' own configuration files are not changed.
- Servers are not available in SSH projects, because the agent runs on the host there.
- Without a custom server, CresoEdit does nothing for this feature. Configured servers are asked only when you open **Settings → Providers**, list their models, or start a chat on them.

## Writing messages

- `Enter` sends, `Shift+Enter` starts a new line. While the agent works, `⌘Enter` steers your message into the running turn; a plain send queues it.
- `@` opens a menu of project files and folders (`agent_file_mentions`). Paste or attach images.
- `/` inserts a saved **skill** (reusable prompt text, managed under **Settings → Skills** or `>Skills` in Quick Open) or runs an agent command such as Claude Code's `/compact` or Codex `/review`.
- **Planned messages:** the clock above the message, right of the approval menu, sends a message at a time you pick, for example after a usage limit resets. Planned messages are sent even with the project's window or, on macOS and Linux, all of CresoEdit closed, and survive a restart (`planned_messages_enabled`). While the project's folder is missing, for example on an unplugged drive, they wait until it is back.
- **Usage limits:** the top left of the message box shows how much of the account's 5-hour limit is used, for example `5h 62%`. Accounts without a 5-hour limit show their first limit, or a fuller one that is at least 70% used. The context window is added from 80%. Click it for every limit with its reset time, the context, the chat's tokens, and the plan. The button next to it reads the limits again; the open list stays open. Chats without limits (such as those on an API key) show the context or tokens instead.
- **Continue after usage limit:** a chat that hit its usage limit sends `continue` on its own when the limit resets (`continue_after_usage_limit`). When the provider names no time, the chat waits for the reset of the fullest limit that is at least 90% used; without one, it stops with the error. It also continues right away when you redeem a reset for its Codex account, or when Codex lifts the limit early: while a chat waits, CresoEdit checks the account's limits about every 15 minutes (nothing is checked while no chat waits).
- **Dictation:** the microphone in the message box (see the `speech-input` topic).
- **Suggest the next message:** turn on **Settings → Agents → Suggest the next message** (`agent_prompt_suggestions`, off by default) to show a gray suggested follow-up in the empty message box after a finished turn. Press `Tab` or click the `Tab` hint to insert the complete suggestion as plain text so you can edit or send it; without a visible suggestion, `Tab` works as before. The suggestion hides as soon as you type, attach something, or send a message (and returns if you clear the box without sending), and never shows while a permission request, plan, or queued message is open. Suggestions are not saved and use a little of your account's limit. After you turn the setting off, a chat that is working right now (or waits for a background task) finishes with suggestions on; they are no longer shown. Currently supported by **Claude Code**, usually from its second answer in a chat on (CresoEdit only shows suggestions delivered by the agent's own CLI, and the CLI decides after which answers it makes one). [`cresocli`](cli.md#commands-and-keys) shows the suggestions as well.
- The thinking level (reasoning effort) stands above the message, left of the approval menu. The row under the message switches the model and the other options the provider offers, such as Claude Code's fast mode (for Claude Code, its mode is set by the approval menu; see Approvals). Each option except the model shows an icon in front of its value (a brain for the thinking level, a bolt for speed); hover it for its name.
- When an agent such as Antigravity offers a **Default** mode, open the approval menu to change it. The agent's modes appear below the editor's approval choices and work independently. The button shows the agent's mode when it differs from **Default**. OpenCode's **Build** and **Plan** stay beside the model.

## Global instructions

CresoEdit has one global `AGENTS.md` for instructions that should apply everywhere, such as the language of answers or your commit style. Open it with **Settings → Agents → Instructions → Open AGENTS.md** or `>Global Instructions` in Quick Open, write plain Markdown, and save.

- **Where it applies:** every new chat in every project and with every provider, and also Creso Pilot, routines, and subagents. AI commit messages, Edit with Agent, and Resolve with Agent do not get it.
- **With project files:** the agent still reads the project's own `AGENTS.md` or `CLAUDE.md`. It is told that the project's instructions win where the two conflict.
- **How the agent gets it:** Claude Code and Codex get it in their system prompt, other providers with the first message of a new chat. It is not shown in the chat.
- **Changes** apply to chats started afterwards. A running chat keeps what it started with; Claude Code and Codex chats also pick changes up when they reconnect.
- **Turning it off:** leave the file empty.
- **Limit:** agents get the first 32 KiB.

The file is `instructions/AGENTS.md` next to `config.toml`. CresoEdit does not read or change `~/.claude/CLAUDE.md` or `~/.codex/AGENTS.md`; Claude Code and Codex still use those themselves.

## Listening to replies

Click the speaker next to **Copy** on a finished reply to listen, then click again to stop. Meanwhile, a speaker marks the chat in the chat list of Agent and in **All projects**. If reading aloud is off or the voice is missing, the button opens **Settings → Speech**. See [Read replies aloud](speech-input.md#read-replies-aloud).

## Approvals

Each chat has an approval mode, set in the menu at the top right of the message box:

| Mode | What the agent may do |
|---|---|
| **Ask** | Asks before commands, edits, and other tool calls. |
| **Auto** | Allows safe workspace actions and asks for risky ones. |
| **Full Auto** | Runs everything without asking. Creso Pilot and routine runs always use it. |

The approval mode applies to every chat of the project and is remembered per project.

When an agent requests several approvals at once, the chat shows one prompt at a time. Answer the current prompt to see the next one. CresoEdit automatically approves its built-in read-only tools, including `list_active_agents` and `get_editor_state`, even in **Ask** mode.

**Claude Code chats** have only this one permission control; Claude's own mode menu is hidden. Claude Code's mode follows the approval mode: **Ask** runs Claude in its Manual mode, so it asks before file edits and commands; **Auto** runs Claude's own Auto mode, which decides on its own and still asks CresoEdit for anything risky; **Full Auto** runs Claude with Bypass permissions. When Claude does not offer Auto or Bypass permissions (for example Auto with a model that does not support it), it runs in Manual mode and CresoEdit answers its permission requests by the approval mode. Delegated Claude subagents follow the same approval mode.

**Codex chats** run commands inside Codex's sandbox without asking: there, they can change files in the project folder and in the temporary folder. When a command needs to leave the sandbox, the approval mode decides: **Ask** and **Auto** ask you before it runs, **Full Auto** allows it. Codex can also let its own reviewer decide (`approvals_reviewer` in Codex's `config.toml`, on by default for some accounts); CresoEdit turns that off for the commands in its chats, so you are the one who is asked. If your organization requires that reviewer, Codex does not work in **Ask** and tells you why; in the other modes, the reviewer decides.

**Plan** in the same menu switches a Claude chat to plan mode: Claude plans before it changes files, and the button shows **Plan**. Choose **Plan** again or an approval mode to leave it. When Claude leaves plan mode after you approve its plan, or switches its mode on its own (for example after **allow all edits** in a permission prompt), CresoEdit puts it back into the mode the approval mode names, so a chat never runs with more permissions than its approval menu shows.

Permission and plan requests appear in the chat; you can also answer them from your phone with the Remote Companion. In the Companion, a Claude chat's options sheet shows the same control as **Permissions** (Ask, Auto, Full Auto, Plan); raising it above the project's approval mode from the phone needs **Allow remote approvals** (Settings → Remote).

## Reviewing what an agent changed

- The **Changed files** bar above the message box lists every file the chat edited, with live `+added / −removed` counts. Click a file to open its diff.
- **Undo changes** on an agent message reverts the file edits of that one reply with a three-way merge, so your own later edits stay. Conflicting files are listed with **Open Local History**. This needs Local History (see the `local-history` topic).
- Codex chats can also be rewound to an earlier message.

## Background work and wake-ups

When Claude schedules a wake-up or starts background work, its chat keeps running and shows when it wakes up or what still runs. The wake-up time is the one Claude names for its wake-up, shown in your local time. **Stop** next to the wake-up time cancels it. Switching projects does not end that work. Subagents that go on in the background count as well.

While only such work is left, the chat's status is **Background** instead of Ready or Idle, also in the Remote Companion. The status bar then shows how many chats work in the background, for example `✦ AI (1 background)`, unless another chat is working or needs an approval.

## Subagents and delegation

Each subagent has a card in the chat with its role, task, status, tool calls and answer. To let a chat delegate to other providers, accounts or models, open **Settings → AI → Delegation**. Delegation starts off.

1. Turn on **Let chats delegate to other agents** and add the allowed agents. Set **Parallel subagents** (default 2, at most 4) and the **Time limit** (default 15 minutes).
2. In the chat header, click the delegation icon (two linked boxes) just left of the account selector to switch it on. The icon is filled while delegation is on. Its tooltip reads **Delegation off** or **Delegation on**.

If delegation is on in Settings but no allowed agent is usable (none added, all switched off, or their provider or account is gone), the icon has a small dot, its tooltip starts with **Delegation: no agents**, and a click opens **Settings → AI → Delegation**.

**How the agent is told.** With delegation on and at least one usable agent, CresoEdit tells the chat's agent to use its `delegate_task` tool instead of its own subagent tool (such as Claude Code's Agent tool) and to use the `review` role for reviews. It also lists the roles your agents have, with their descriptions and whether they are read-only. Claude Code and Codex get this once in their system prompt; other providers get it with the first message. Every later message carries a one-line reminder, so the agent keeps using delegation in long chats and after compaction. If you turn delegation on in a running chat, the next message brings the full guidance. Neither the guidance nor the reminder appears in the chat, in the saved chat, or in the Remote Companion. Without a usable agent, nothing is sent and the agent works as usual.

**Which agent runs a task.** When the agent names only a role, CresoEdit picks the agent. It skips agents it knows cannot run now: an account in its usage limit, or a readiness problem found when the agent last listed the available agents. For read-only roles (`review`, `explore`, and your own read-only roles), CresoEdit prefers an agent from another provider than the chat's, so a review in a Claude chat goes to Codex if one is ready. If only same-provider agents are ready, the result says the run came from the same provider. When the agent names a specific agent, CresoEdit runs exactly that one, but refuses it while its account is in its usage limit. The agent list marks such agents as not ready (for example "Usage limit, resets at 14:30") and shows which agents use another provider.

**Effort.** Each allowed agent can have its own reasoning effort, for example a fast model on low effort with the role `fast` and a strong model on high effort with the role `review`. Choose it next to the agent's model in **Settings → AI → Delegation**. The subagent card and the list the chat's agent sees name the effort (`Codex · Work · gpt-5 · effort high`). If the task moves to another agent, that agent uses its own effort. An effort the model does not offer is ignored, and the subagent runs with the provider's default.

**Usage limits.** CresoEdit knows an account is in its usage limit when a chat, Creso Pilot run, or subagent on that account hit it, until the reset time it saw. For Codex it also uses the limits it already reads. It never waits for a reset. If a subagent hits its usage limit mid-run, CresoEdit retries the task once on the next ready agent with the same role, on the same card, and the result says so. If no agent is ready, the reminder says so with the reason and reset time, and the agent uses its own subagents. It switches back once an agent is ready again.

Switch an agent off to keep its account, model, effort and roles but exclude it from new tasks. When the chat asks for available agents, CresoEdit checks readiness and reports problems such as a missing CLI, a signed-out account or an untrusted folder. For Cursor, run `agent` once in the project folder to review its trust prompt.

Use `fast` for small tasks, `implement` for a focused change with tests and `docs` for writing. The `review` and `explore` roles are read-only. You can also define your own roles with a description and a read-only switch. Deleting a role removes it from all agents. Read-only tasks require a compatible agent (Codex or Claude Code). CresoEdit uses the provider's restricted mode, refuses permission requests and flags any file changes reported despite the restriction.

For example, ask the chat to “Search for callers in the background while you review the diff.” The agent can check progress, wait for any or all results, or stop individual runs. By default, when the last background task finishes or one fails, a message from CresoEdit starts a new turn. Tasks the chat is already waiting for skip that notification. Turn off **Wake the chat when a background subagent finishes** to avoid automatic turns.

Ask a follow-up within ten minutes of a successful run to reuse that subagent’s context. The new answer appears below the previous one on the same card. Closing the chat ends these sessions. The time and parallel limits also apply to follow-ups.

All subagents share the project folder. Give parallel editors separate files and check their results. The chat receives a warning if concurrent runs report edits to the same file. Writable agents follow the chat’s approval mode and ask for permission in the chat. Subagents cannot delegate further. Stop one with **■** on its card or stop the chat’s turn to cancel its active tasks.

A subagent card's status reads **Queued**, **Running**, **Done**, **Failed** (an error or the time limit), **Stopped** (stopped with its ■ button, with the chat's Stop button, or by its provider), or **Skipped**. **Skipped** means no agent could run the task, for example because every agent with that role is in its usage limit. The card shows the reason (such as "No agent ready for `review`: Codex · Work (Usage limit, resets at 14:30)"). The chat's agent then does the task itself, with its own subagent if it wants, and tells you the cross-provider review was skipped. The Remote Companion shows the same status.

**Background subagents of the provider itself.** Claude, for example, can start a subagent and go on without waiting for it. The subagent stays in the strip above the message box, and its card shows **Running**, until it is done, also between its tool calls and after the main answer has ended. Then the card shows **Done**, **Failed**, or **Stopped**. If the agent gives it more work, its card shows **Running** again. When the agent's process ends, for example because you close CresoEdit, subagents that were still working show **Stopped**. Antigravity, Cursor, and OpenCode do not report when a background subagent ends, so CresoEdit shows it as **Running** until the agent's turn ends.

## MCP servers

- **CresoEdit's own server** (`cresoedit`, on by default under **Settings → MCP Servers**) gives new chats read-only tools: `list_active_agents` (other chats working in the same repository), `get_editor_state` (open file, cursor, selection, tabs), `get_diagnostics` (editor errors and warnings), and `search_docs` / `get_doc` (this documentation and the extension developer guide). These tools are approved automatically. Chats reach the server through a private local connection: a socket in a user-only folder on macOS and Linux, a named pipe that only your Windows user can open on Windows. Each chat has its own token, so it can use only the tools it was given.
- **Your own servers:** **Settings → MCP Servers → Add server** with a name, a command (like `npx @modelcontextprotocol/server-postgres`), arguments, environment variables, and secret variables (stored outside `config.toml`), for all projects or one project. New chats get the enabled servers. With **Allow agents to propose MCP servers** on, an agent chat can also propose a new server for you to confirm (see [Setting up CresoEdit from a chat](#setting-up-cresoedit-from-a-chat)).
- **Extensions** can add MCP servers too; turn each one on in the details of the extension under **Settings → Extensions**.
- MCP tool calls show in the chat as "Server · tool" with their arguments and result.

## Setting up CresoEdit from a chat

Agents can answer questions about CresoEdit and, if you allow it, set it up for you. Both need CresoEdit's own MCP server (on by default under **Settings → MCP Servers**). Once a day, a new chat shows a tip with a prompt to try, such as creating a theme or a routine: click it to put it into the message box, or click **×** to turn tips off (**Settings → Agents → Chat → Tips in new chats**, `agent_chat_tips`).

- **Reading:** `get_settings` returns the current settings by section (editor, appearance, font, files, languages, agents, git, terminal, speech, application, keybindings, skills, extensions, agent_profiles, tasks, routines, pilot, snippets) or by dotted key, such as `terminal.font_size`. A setting is proposed by the key inside its section (`font_size`); a key written with the section in front (`font.font_size`) works too, and an unknown key gets an error naming the closest setting keys so the agent can try again. `open_settings` opens the Settings page the agent names. Both are approved automatically.
- **Proposing:** turn on **Allow agents to propose changes to CresoEdit** in the setup wizard, where it is preselected, or under **Settings → Agents → Setup changes** (off until you turn it on in one of them). New chats then get `propose_changes`. It is never approved automatically like the read-only tools; Creso Pilot and routine runs do not get it.
- **What an agent can propose:** settings, the keymap preset and single keyboard shortcuts, installing, removing, enabling, or disabling extensions from the official catalog and their settings, user snippets, chat skills, agent accounts (new account and name only), project tasks, routines, and Creso Pilot settings (except switching to **Merge into the base branch**).
- **New MCP servers:** turn on **Allow agents to propose MCP servers** under **Settings → Agents → Setup changes** as well (off by default; it needs the setting above). New chats can then propose adding a command-based MCP server, such as "add the Postgres MCP server for this project": its name, command, arguments, plain environment variables, secret variables by name only, and whether it is for this project (the default) or all projects. Agents can only add new servers: they cannot change, disable, or remove existing ones (yours or an extension's), use the name `cresoedit`, or set a secret's value. You enter secret values yourself in **Settings → MCP Servers**. Applying it saves the server exactly as **Add server** would, turned on; new chats get it, running chats do not. While the setting is off, an MCP server change is refused with an error for the agent and the rest of the proposal is unaffected. Creso Pilot and routine runs never get this.
- **The dialog:** CresoEdit checks every change first. If one is invalid, nothing is shown and the agent gets the error for each change. Otherwise one dialog shows which chat asks and lists every change with its current and new value. Task commands and routine prompts are shown in full, native extensions, routines, and new MCP servers carry a warning, and every change is checked by default except new MCP servers, which show the full command, every variable, and the secret names and start unchecked. Uncheck what you do not want, then choose **Apply selected**, or **Reject**. Closing the dialog rejects everything. The agent learns for each change whether it was applied, rejected, or failed. A chat can have only one proposal open at a time. A proposal stays open until you answer it, or until you stop or close the chat. An agent waits only so long, from a minute to half an hour depending on the agent, and then goes on without the answer; you can still apply the changes, and the agent learns the result with your next message. You can also [confirm changes in the phone app](remote-companion.md#use-the-phone-app).
- **Never changeable by an agent:** Remote Companion, Git profiles and commit identity, approval and permission modes, existing MCP servers (yours and extensions'; agents can only propose new ones while **Allow agents to propose MCP servers** is on), environments and environment variables (also those of tasks), secrets and tokens, updates, the terminal shell, local formatters, the built-in MCP server setting, and these two Setup changes settings themselves. These settings are also left out of what `get_settings` returns.

## The chat manager

Agents and chats run in a program of their own without a window, `cresoedit --chat-manager`. CresoEdit starts it by itself, one for all windows and editors of your user. The terminal program [`cresocli`](cli.md) contains it as well (`cresocli --chat-manager`) and shows the same chats, so either program works without the other. You do not have to set anything up. It ends on its own once no editor and no `cresocli` is open, no agent works or waits for your answer, and no message is planned.

- **If it ends unexpectedly,** CresoEdit starts it again at once and shows your saved chats. An answer that was being written is marked as interrupted; at most its last 15 seconds are missing.
- **A message that may not have arrived** (CresoEdit or the manager ended while it was being sent) is never sent again by itself. The chat shows it with **Send again** and **It arrived**.
- **If it does not start** or ends several times in a row, a notice says why and offers **Try again**. The files of your project stay usable meanwhile.

### Agents go on while CresoEdit is closed

On macOS and Linux, an agent goes on working when you quit CresoEdit, when it is updated, or when the terminal it was started from is closed. When you open CresoEdit again, the chat shows everything that happened. On Windows, agents end with the last editor.

- **Quitting while agents work** asks once: **Quit, Agents Go On** or **Stop and Quit**. Turn the question off under **Settings → Agents → Automation** (`confirm_quit_with_agents`); agents then go on.
- **When an agent needs your answer** and neither CresoEdit nor `cresocli` is open, a system notification says so. A click opens the chat in CresoEdit; without the app, it names the command that does. It waits a few seconds first, so a restart shows nothing. Turn it off with **Notify when an agent asks** (`notify_agent_questions`).
- **Planned and queued messages** are sent at their time, also without an editor.
- **Undo changes** works for these answers as well, as long as Local History is on.
- **What is missing without an editor:** the tools and keys of extensions, and the project's environment, for an agent that starts then. The chat says so. An agent that was started with them keeps them. An agent in a place an extension provides, such as a sandbox, ends with the editor. In SSH projects, the login stays open as long as an agent works there.
- **Creso Pilot, routines, and Live** need an open editor. They start nothing new without one, but an agent that already works for them finishes its answer.
- **When you log out, restart, or shut down,** all agents end with your session. Over SSH, closing the connection is no logging out: they go on.

### After an update

A new version of CresoEdit takes the chats over at once when nothing works. While an agent works or waits for your answer, the older chat manager keeps running, and a notice names the chats it waits for. **Stop and update now** stops these agents; their chats stay. A paired phone, unread answers, and queued or planned messages do not hold the change up, and none of them is lost or sent twice. If the new version does not start, the old one goes on.

### Where chats are saved

- Every chat has a file of its own in `chats` in CresoEdit's data folder (Linux: `~/.local/share/cresoedit`, macOS: `~/Library/Application Support/cresoedit`, Windows: `%APPDATA%\cresoedit`).
- **Chats of 4.6 and earlier** are taken over when you open their project. The old folder `agent-chats` stays as it is, so 4.6 still opens with the chats it had. If you go on in 4.6 and come back, the new messages come along. A chat that went on in both versions is kept twice, and a notice says so.
- **Waiting and planned messages** that come from the old version are paused, because it could have sent them as well. **Send them** in the chat goes on.
- **Problems with the files** show as a notice above the chat: a damaged file (a copy is kept), a chat of a newer version (update CresoEdit), or a full disk (free some space; CresoEdit keeps trying to save).

## Chats on another computer

CresoEdit can open the projects of another computer that runs CresoEdit too, and show their chats, Creso Pilot, and routines in the normal chat view. Connect it under **All projects** (`⌘⇧P`) with **Connect to another computer…**. How it works, and what only works on the other computer: [Open projects of another computer](remote-companion.md#open-projects-of-another-computer).

## Other agent features

- **AI commit messages** in the Git panel, written by the agent set in `commit_message_agent`.
- **Edit with Agent** (`⌘⇧I`) for inline edits of a selection.
- **Resolve with Agent** proposes how to resolve a single merge conflict in the editor (see the `git-and-github` topic).
- **Pull request reviews** and **Fix and merge with agent** (see the `git-and-github` topic).
- **Creso Pilot** turns GitHub issues into pull requests (see the `creso-pilot` topic); **Routines** run prompts on a schedule (see the `routines-and-tasks` topic).
- **Mark a chat** to come back to it: right-click its tab and choose **Mark Chat**. It is highlighted in the dock, the chat list, and the Remote Companion until you choose **Remove Mark**, also after a restart or after archiving and restoring it.
- **Archive** finished chats; archived chats can be searched and restored.
- **Import chats from Claude Code, Codex, and Antigravity:** newly added local projects automatically search for earlier chats from those tools and place them in the project's archive with their original title, date, and source-tool label (`import_chats_on_add`, on by default). CresoEdit remembers its own session IDs across projects and deletions so those sessions stay out of imports. A shared notice offers **Show** and **Undo** for all imports it lists. Undo stops the remaining setup imports, includes the project currently finishing, and keeps chats you have continued. If removal fails, use **Undo** again to retry. To import chats later or for an existing project, click **Import chats** next to the rename pencil in the **Projects** sidebar and choose which chats or tools to import. Restoring an imported chat lets you continue with any enabled provider using history handoff; external tool files are only read and never modified.
- **Message times** next to each message's author: only the time for today, otherwise **Yesterday** or the date. Turn them off under **Settings → Agents → Chat → Message times** (`agent_message_times`). Messages saved before this feature have no time.
