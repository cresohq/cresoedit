# Remaining manual checks

## #188 — CRLF hunks on macOS

1. In a scratch repository with `core.autocrlf=false`, commit a CRLF text file and edit two lines far enough apart to produce two hunks.
2. In CresoEdit, click the second hunk’s line number in the diff gutter and stage it. Unstage it from the staged diff, then select and discard the second hunk from the unstaged diff. Each action should affect only that hunk. Narrow the diff pane and repeat using the overflow menu. The file should keep its CRLF line endings.

## #192 — An authenticated older GitHub CLI

1. With an older `gh` that rejects `gh auth status --active`, sign in to a test account and click **Check** under **Settings → Agents → GitHub CLI**. The account name should appear.
2. Open **Pull Requests** and **Creso Pilot** in a test repository with a GitHub remote. Both should recognize the sign-in and load their lists.

## #275 — Nested file creation on macOS

1. In a scratch project, select a folder and submit `one/two/file.txt` in the Explorer’s **New File** field. The Explorer should reveal the new folders and file under the selected folder, and the file should open in the editor.
2. Create a directory symlink in the project pointing outside it and try to create a file through that symlink. The Explorer should show an error and leave the destination untouched.
