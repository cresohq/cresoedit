cresocli - agent chats in the terminal
======================================

Do not open cresocli with a double-click. It is a program for the terminal, and
macOS blocks such downloads in the Finder ("Apple could not verify ..."), although
this one is signed and notarized by Apple. Started in the Terminal, it works.


INSTALL

1. Open the Terminal app.
2. Copy this line into it and press Return. If this folder is not in your
   Downloads, change the path:

   mkdir -p ~/.local/bin && install -m 755 ~/Downloads/cresocli/cresocli ~/.local/bin/

3. Copy this line as well, so that the Terminal finds cresocli:

   echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.zshrc

4. Open a new Terminal window. You can delete this folder now.

Easier ways, without this download:
- In the CresoEdit app: Settings > Application > Terminal Command > Install
- With Homebrew: brew install cresohq/tap/cresocli


START

   cd my-project
   cresocli

Be connected to the internet the first time: macOS then asks Apple about the program.
cresocli uses the agents on your computer, for example Claude Code or Codex.
See which ones it finds with: cresocli --list-providers


UPDATE AND REMOVE

   cresocli update
   rm ~/.local/bin/cresocli


Manual: https://github.com/cresohq/cresoedit/blob/main/docs/user/cli.md
