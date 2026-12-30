cresocli - agent chats in the terminal
======================================

cresocli is a program for the terminal. A double-click in the file manager does not
start it.


INSTALL

1. Open a terminal in this folder.
2. Run:

   mkdir -p ~/.local/bin && install -m 755 cresocli ~/.local/bin/

3. Open a new terminal and run: cresocli --version
   If the shell does not find it, add this line to ~/.bashrc or ~/.zshrc and open
   another terminal:

   export PATH="$HOME/.local/bin:$PATH"

You can delete this folder afterwards.

Easier ways, without this download:
- In the CresoEdit app: Settings > Application > Terminal Command > Install
- With Homebrew: brew install cresohq/tap/cresocli


START

   cd my-project
   cresocli

cresocli uses the agents on your computer, for example Claude Code or Codex.
See which ones it finds with: cresocli --list-providers


UPDATE AND REMOVE

   cresocli update
   rm ~/.local/bin/cresocli


Manual: https://github.com/cresohq/cresoedit/blob/main/docs/user/cli.md
