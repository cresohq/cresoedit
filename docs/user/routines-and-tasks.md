# Routines, tasks, and environments

**Routines** run an agent prompt on a schedule. **Tasks** are saved shell commands you run in the terminal. **Environments** are named sets of environment variables per project that new terminals and tasks use.

## Routines

A routine is a prompt an agent runs on a schedule, for example "Every weekday at 08:00: triage new issues". Each run starts a new chat in **Full Auto** mode.

- Open the full-window AI workspace (`⌘I`) → **Routines**. Routines are on by default; turn them off under **Settings → Agents → Routines** (`routines_enabled`). Turning them off also stops a running routine.
- **New routine** asks for:
  - **Name** and **Prompt**.
  - **Schedule**: daily, every weekday, weekly on a day, or **Custom…** with **Repeat every** (for example every two weeks on Monday and Thursday), a start date, and **Ends** (never, on a date, or after a number of runs).
  - **Works in**: the project folder itself, or a separate Git worktree for each run.
  - **Agent**, account, model, and thinking level for the runs.
  - **Catch up a missed run**: a run missed while CresoEdit was closed or the computer slept runs once when CresoEdit opens again (on by default).
- The first time you save a routine, CresoEdit warns that agents run without asking; confirm with **I understand**.
- Each routine shows its schedule, next run, and last result. **Run now** runs it by hand, **Pause** and **Resume** stop and continue the schedule, **Open last chat** shows the chat of the last run, and **Stop** ends a running run.
- When the routine's agent hits a usage limit, the run falls back to the Creso Pilot providers of the project.
- Routines start while CresoEdit is open. When you quit during a run on macOS or Linux, its agent [finishes in its chat](agents.md#agents-go-on-while-cresoedit-is-closed), and the run is listed as stopped. No new run of the routine starts while that agent works. You can also create, edit, run, pause, and delete them from your phone (see the `remote-companion` topic); they still run on the computer. If a routine is changed or deleted elsewhere while you edit it, saving tells you first and keeps what you typed; save again to use your version.

## Tasks

A task is a named shell command such as `cargo test` or `npm run dev`.

- **Run Task** (`⌘⌥R`, `Ctrl+Alt+R` on Linux), the command palette, or the **▶ Run Task** button in the terminal panel opens the task picker. Pick a task to run it in a new terminal tab.
- Add, edit, rename, and delete tasks right in the picker.
- Tasks are stored in the project in `.cresoedit/tasks.toml`, so you can commit them:

```toml
[[task]]
name = "Test"
command = "cargo test"        # run through your shell, so &&, pipes, and $VAR work
cwd = "crates/core"           # optional, relative to the project root

[task.env]                    # optional extra variables
RUST_LOG = "debug"
```

- **Settings → Tasks** lists the project's tasks and can open the tasks file or copy its path.
- In the terminal, `⌘`-click (`Ctrl`-click on Linux) a `file:line` to open it.

## Environments

Environments switch named sets of environment variables per project, such as Staging or Production, without editing each task.

- Create, duplicate, and edit them under **Settings → Environments** (name, color, variables, and secret values that stay masked until you reveal them), or import a `.env` file. The `.env` file is never changed, and nothing in it is run or expanded.
- Once a project has environments, the status bar shows the active one next to the Git branch: click it to switch, go back to **None**, or create, import, and manage environments. Quick Open has the same choices under `>Environment`.
- Switching to an environment named Production asks first, and the status bar shows it in red.
- Only **new** terminals and tasks of the project use the active environment; a task's own variables win. Running processes keep theirs, and Git and formatters never see it. Agent chats use it only when you turn on **AI agents** for that environment.
- Environments are stored on your computer per project, not in the project. Secret values are kept in a separate file only you can read.
- Hide the status bar indicator with `status_bar.environment` (or right-click the status bar).

## Terminal

The integrated terminal (`⌘Y`, `Ctrl+J` on Linux) has tabs, find (`⌘F`, `Ctrl+Shift+F` on Linux), and follows the theme. Choose the shell, font size, and scrollback under **Settings → Terminal** (see the `settings` topic). In SSH projects, terminals and tasks run on the remote host.

Terminal tabs belong to the project they were opened in. When you switch projects in a window, the panel shows the tabs of the new project, or opens a shell in its folder if it has none. Terminals and tasks of the other project keep running in the background and are there again when you switch back. Closing the window ends them.

### Windows terminals and tasks

Press Ctrl+J for the terminal or Ctrl+Alt+R for the task picker. Under **Settings → Terminal → Shell**, choose the executable for Command Prompt (CMD) or PowerShell. The selection applies to new terminals and task launches. Leave it empty to keep the default: terminals start PowerShell (PowerShell 7 if it is installed under Program Files, otherwise the Windows PowerShell that comes with Windows), and tasks run in Command Prompt, so commands joined with `&&` work. A SHELL variable set by Git Bash is ignored. Existing tabs keep their shell.

If the selected shell cannot start, the terminal shows its path and the reason (for example, that the file was not found). While the terminal has focus, Ctrl+C stops the running program and keeps the shell, and Ctrl+W goes to the shell instead of closing an editor tab. Closing a terminal tab also ends the programs started in it.

Write task commands in the selected shell’s syntax (CMD without a selection). For example, use `echo %PORT%` in CMD or `Write-Output $env:PORT` in PowerShell. A task’s working directory is relative to the project root. For a network share, use PowerShell or a mapped drive. CMD cannot use a UNC working directory.
