cresocli - agent chats in the terminal
======================================

cresocli is a program for the terminal. Install it once, then start it in Windows
Terminal or PowerShell instead of with a double-click.


INSTALL

1. Unpack the ZIP file, if you are reading this inside it.
2. Open PowerShell in the folder that contains this file.
3. Copy these lines into it and press Enter:

   $folder = "$env:LOCALAPPDATA\Programs\cresocli"
   New-Item -ItemType Directory -Force $folder | Out-Null
   Copy-Item -Recurse -Force .\* $folder
   [Environment]::SetEnvironmentVariable("Path", [Environment]::GetEnvironmentVariable("Path", "User") + ";$folder", "User")

4. Open a new terminal and run: cresocli --version

The program has no Windows (Authenticode) signature. Windows may ask before the first
start, or Smart App Control may block it.

Easier, without this download: in the CresoEdit app, open
Settings > Application > Terminal Command and choose Install.


START

   cd my-project
   cresocli

cresocli uses the agents on your computer, for example Claude Code or Codex.
See which ones it finds with: cresocli --list-providers


UPDATE AND REMOVE

   cresocli update

To remove it, delete the folder %LOCALAPPDATA%\Programs\cresocli and its entry in
the Path of your user.


Manual: https://github.com/cresohq/cresoedit/blob/main/docs/user/cli.md
