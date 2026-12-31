<p align="center">
  <img src="docs/media/cresoedit-paper.webp" width="96" height="96" alt="CresoEdit app icon">
</p>

<h1 align="center">CresoEdit</h1>

<p align="center"><strong>English</strong> · <a href="README.zh-CN.md">简体中文</a></p>

<p align="center"><strong>One editor. Multiple AI agents.</strong></p>

<p align="center">
  Run Claude Code and Codex side by side in a native code editor for Linux, macOS, and Windows.
  Review each agent’s changes, undo a single reply, or let Creso Pilot turn GitHub issues into pull requests.
</p>

<p align="center">
  <strong><a href="https://edit.creso.dev/download/">Download</a></strong>
  · <a href="https://edit.creso.dev">Website</a>
  · <a href="https://edit.creso.dev/docs/">Docs</a>
  · <a href="https://edit.creso.dev/changelog/">Changelog</a>
  · <a href="https://github.com/cresohq/cresoedit/discussions">Discussions</a>
</p>

<p align="center">
  <a href="https://github.com/cresohq/cresoedit/releases/latest"><img src="https://img.shields.io/github/v/release/cresohq/cresoedit?label=release&amp;color=1f6feb" alt="Latest CresoEdit release"></a>
  <a href="https://github.com/cresohq/cresoedit/releases"><img src="https://img.shields.io/github/downloads/cresohq/cresoedit/total?color=1f6feb" alt="Total downloads"></a>
  <a href="https://github.com/cresohq/cresoedit/actions/workflows/ci.yml"><img src="https://github.com/cresohq/cresoedit/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-6e7781" alt="GPL-3.0 License"></a>
</p>

https://github.com/user-attachments/assets/df954a61-cc7c-46b6-a541-98064b6cec13

## Why CresoEdit?

- **Truly native.** Written in Rust on our own UI kit, [`creso-kit`](kit/README.md), and rendered on the GPU. No Electron, no WebView, and not a VS Code fork.
- **Bring your own agent.** Nine agent CLIs in one chat UI, with the subscriptions you already have. Switch provider or account mid-conversation.
- **Light and responsive.** With the same project open, CresoEdit 5.0.0 used 97 MiB of memory, Zed 1.33.0 258 MiB, and VS Code 1.151.1 1,195 MiB. [How we measured](https://edit.creso.dev/performance/)
- **Local-first and open source.** No telemetry, licensed under the GPL-3.0. [Every network connection](https://edit.creso.dev/privacy-first/) is documented.

![CresoEdit in the Paper theme with a Claude Code chat in the agent dock on the left, a TypeScript file in the editor, and the project files on the right.](docs/media/workspace.webp)

## Features

- **[Agents](https://edit.creso.dev/agents/):** OpenAI Codex, Claude Code, Google Antigravity, Cursor Agent, OpenCode, Pi, GitHub Copilot, Qwen Code, and xAI Grok Build, next to your code or in the whole window. See and undo what each message changed, let agents ask each other, use your own models, and [schedule prompts](https://edit.creso.dev/docs/routines/).
- **[Creso Pilot](https://edit.creso.dev/pilot/):** label GitHub issues `agent:ready` and press **Play**. Each one is worked on in its own Git worktree and ends with a pull request or a merge. When an agent hits its usage limit, the next one continues.
- **[Editor](https://edit.creso.dev/features/):** Quick Open, multi-cursor, go to definition without a language server, Git with inline blame and conflict resolution, pull requests and GitHub Actions, a terminal, and [remote SSH projects](https://edit.creso.dev/docs/ssh/).
- **[Phone app](https://edit.creso.dev/phone/):** follow your agents, approve what they do, and control the Pilot from an iPhone, iPad, or Android device.
- **[`cresocli`](https://edit.creso.dev/cli/):** the same agent chats in a terminal, also over SSH and without the editor.
- **[Extensions](https://edit.creso.dev/extensions/):** language packs, tables and Excel files, PDFs, images, hex, and Joplin, or [your own in Rust](https://edit.creso.dev/docs/rust-extensions/), which your agent can build with our [skill](skills/cresoedit-extension/SKILL.md).
- **[Themes](https://edit.creso.dev/themes/):** 19 built in, from Obsidian to Paper, or [create your own](https://edit.creso.dev/docs/themes/).

![The Creso Pilot view while it runs: Claude Code works on one issue, three more wait in the queue, two have an open pull request, and one manual test is left.](docs/media/creso-pilot.webp)

## Install

| System | Requirements | Install |
| --- | --- | --- |
| **macOS** | Apple Silicon, macOS 13 or later | `brew install --cask cresohq/tap/cresoedit` or the [ZIP](https://edit.creso.dev/download/#mac) |
| **Linux** | x86_64 or aarch64, Wayland or X11, glibc 2.39 or later | [AppImage, `.deb`, pacman package, or `.tar.gz`](https://edit.creso.dev/download/#linux) |
| **Windows** | x64 | [Setup program or portable ZIP](https://edit.creso.dev/download/#windows) |

All files and checksums are also on the [release page](https://github.com/cresohq/cresoedit/releases/latest). The Windows packages have no publisher certificate, so Windows may warn about them or block them: [what to do](https://edit.creso.dev/windows/). Shortcuts and Mac keyboards on Linux: [CresoEdit on Linux](https://edit.creso.dev/linux/).

Or let your coding agent do it. Paste this prompt:

```text
Install CresoEdit on this computer. Follow https://edit.creso.dev/install.md
```

New here? Start with [Getting started](https://edit.creso.dev/docs/getting-started/) or [run Claude Code and Codex side by side](https://edit.creso.dev/guides/claude-code-and-codex/).

## Build from source

Install `rustup` and the [packages for your system](CONTRIBUTING.md#set-up), then:

```bash
git clone https://github.com/cresohq/cresoedit.git
cd cresoedit
cargo run --locked -p creso-app
```

## Contributing

Bug reports, fixes, and new language packs are welcome. If something doesn't work, [open an issue](https://github.com/cresohq/cresoedit/issues/new); for questions and ideas, use [Discussions](https://github.com/cresohq/cresoedit/discussions). To change code, start with [CONTRIBUTING.md](CONTRIBUTING.md). Report security problems privately as described in [SECURITY.md](SECURITY.md).

## License

Copyright © 2026 CresoHQ and contributors. CresoEdit is free software under the [GNU General Public License v3.0 or later](LICENSE). Two parts differ:

- The extension SDK ([`crates/creso-extension-api`](crates/creso-extension-api)), its examples, and the extension template are under the [MIT license](crates/creso-extension-api/LICENSE-MIT) or the [Apache License 2.0](crates/creso-extension-api/LICENSE-APACHE), at your option, so extensions can use any license.
- The phone app ([`mobile/`](mobile/README.md)) has [additional permissions](mobile/LICENSE) that allow distributing it through app stores.

[Third-party notices](licenses/README.md)

<p align="center">
  <a href="https://rustyard.store/apps/cresoedit/"><img src="https://rustyard.store/badge.svg" alt="Listed on Rustyard"></a>
  <a href="https://github.com/jaywcjlove/awesome-mac#ides"><img src="https://awesome.re/mentioned-badge.svg" alt="Mentioned in Awesome Mac"></a>
  <a href="https://github.com/abordage/awesome-mac#-50-rising"><img src="https://img.shields.io/badge/mentioned%20in-Awesome%20Mac%20%28abordage%29-8a3d76" alt="Mentioned in Awesome Mac by abordage"></a>
  <a href="https://github.com/serhii-londar/open-source-mac-os-apps#editors"><img src="https://img.shields.io/badge/mentioned%20in-Open%20Source%20Mac%20OS%20Apps-57606a" alt="Mentioned in Open Source Mac OS Apps"></a>
</p>
