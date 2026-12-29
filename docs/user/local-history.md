# Local History

Local History records every version of your project files that CresoEdit sees on disk: your saves, an agent's edits, and changes by other tools. You can compare and restore earlier versions of a file, and undo the file changes of a single agent message. It works without Git and stays on your computer.

## Restoring an earlier version

1. Right-click a file in the Explorer or its editor tab and choose **Local History…** (**Local History (Turned Off)** while recording is off).
2. The list shows the recorded versions with their time and source (saved or changed on disk, or the agent turn that changed it). **changes unknown** means that a recorded version is damaged or cannot be read, so its changed lines cannot be counted.
3. Select a version to compare it with the current file, then **Restore This Version**.

A restore writes the file like a normal save and keeps its attributes, owner, and hard links. Restoring is recorded as a new version, so you can go back again.

## Undoing an agent message

Every agent message that changed files has **Undo changes**. It reverts the file edits of that one reply with a three-way merge: changes made afterwards by you or by other agents are kept. When someone else changed the same lines afterwards, CresoEdit lists those files instead of overwriting them, each with **Open Local History** so you can resolve them by hand.

This also works for answers an agent gave while CresoEdit was closed: the chat manager then records the files of the project. A change made by something else while nobody recorded the project is never undone; CresoEdit lists the file instead.

The **Changed files** bar of a chat and the list of changed files a new agent session gets (`handoff_changed_files`) also come from Local History; changes no agent claimed show as "unknown source".

## Settings

**Settings → Files & Folders → Local History**:

| Setting | Key | Default |
|---|---|---|
| **Record Local History** | `local_history.enabled` | on |
| **Keep for** (days) | `local_history.keep_days` | 14 |
| **Maximum size per project** (MB) | `local_history.max_size_mb` | 512 |

- **Disk space** shows how much Local History uses for the open project and in total. **Clear for this project** and **Clear all** delete it after asking.
- Smaller limits take effect right away; the oldest versions are removed first.
- While Local History is off, nothing is recorded, **Local History…** and **Undo changes** are greyed out, and what was already stored stays until you clear it.
- Files ignored by Git (such as build output) are not recorded.

The history is stored in CresoEdit's data folder (`~/Library/Application Support/cresoedit/` on macOS, `~/.local/share/cresoedit/` on Linux, `%APPDATA%\cresoedit\` on Windows), not in your project.
