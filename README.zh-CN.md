<p align="center">
  <img src="docs/media/cresoedit-paper.webp" width="96" height="96" alt="CresoEdit 应用图标">
</p>

<h1 align="center">CresoEdit</h1>

<p align="center"><a href="README.md">English</a> · <strong>简体中文</strong></p>

<p align="center"><strong>一个编辑器，多个 AI 智能体。</strong></p>

<p align="center">
  在适用于 Linux、macOS 和 Windows 的原生代码编辑器中，同时使用 Claude Code 和 Codex。<br>
  查看每个智能体的改动，撤销单条回复的修改，或者让 Creso Pilot 把 GitHub issue 变成 pull request。
</p>

<p align="center">
  <strong><a href="https://edit.creso.dev/download/#linux">下载 Linux 版</a></strong>
  · <strong><a href="https://edit.creso.dev/download/#mac">下载 macOS 版</a></strong>
  · <strong><a href="https://edit.creso.dev/download/#windows">下载 Windows 版</a></strong>
  · <a href="https://edit.creso.dev">官网</a>
  · <a href="https://github.com/cresohq/cresoedit/discussions">讨论区</a>
</p>

> **4.5.0 之后的版本提供简体中文界面（Beta）。** 在 **Settings → Application → Language** 中选择 **简体中文 (Beta)** 即可切换；文档目前只有英文。发现翻译不准确？欢迎在 [#676](https://github.com/cresohq/cresoedit/issues/676) 留言指正。
>
> 如果本页与[英文 README](README.md) 有出入，以英文版为准。

![CresoEdit 主窗口：左侧是智能体对话，中间是 TypeScript 代码，右侧是项目文件列表。](docs/media/workspace.webp)

## 为什么选择 CresoEdit？

- **真正的原生应用。** 使用 Rust 和自研的 UI 工具包 [`creso-kit`](kit/README.md) 编写，由 GPU 渲染。不用 Electron，不用 WebView，也不是 VS Code 的分支。
- **使用你自己的智能体。** 在同一个对话界面中使用九种智能体 CLI，可以在对话中途切换服务商或账号，并继续使用已有的订阅。
- **从 issue 到 pull request。** Creso Pilot 会处理带有 `agent:ready` 标签的 issue，并为每个 issue 提交 pull request，或直接合并到基础分支。
- **保持流畅。** 文件读写、索引、搜索和 Git 操作都在后台运行，语法高亮按需加载。
- **本地优先，开源。** 没有遥测，采用 GPL-3.0 许可证。

## 主要功能

### 智能体

按 `⌘L`（Linux 和 Windows：`Ctrl+L`）在代码旁边打开对话，按 `⌘I`（`Ctrl+I`）让智能体使用整个窗口。

支持的智能体：OpenAI Codex、Claude Code、Google Antigravity、Cursor Agent、OpenCode、Pi、GitHub Copilot、Qwen Code 和 xAI Grok Build。可以在 **Settings → Providers** 中安装、更新和启用。可用的模型和账号功能取决于各个服务商。

- 查看对话改动过的所有文件，并撤销单条消息的修改。
- 通过 **Settings → Providers → Custom servers** 连接 LM Studio、llama.cpp 等服务器，使用自己的模型；同一页面的 **Local models** 可以设置 Ollama。
- 定时发送消息，或按计划运行提示词。
- 在 macOS 和 Linux 上，关闭 CresoEdit 后智能体会继续工作。
- 下载 Whisper 模型后，可以离线语音输入。

### Creso Pilot

给 issue 加上标签，按下 **Play**，每个 issue 都会在独立的 Git worktree 中处理，你可以实时查看过程。如果某个智能体达到用量上限，下一个会接着处理。此功能需要 GitHub CLI（`gh`）。详见 [Creso Pilot 指南](docs/creso-pilot.md)（英文）。

![Creso Pilot 界面，Claude Code 正在处理一个 issue，队列中还有三个。](docs/media/creso-pilot.webp)

### 编辑器

- 快速打开文件、多光标、代码折叠、代码片段、保存时格式化、分屏和小地图。
- 无需语言服务器即可跳转到定义。
- 内置 Git：暂存、提交、同步、切换分支和行内 blame。
- 内置终端和项目任务。
- 通过 SSH 编辑远程项目，终端、搜索、Git 和智能体都在远程主机上运行。
- 19 个内置主题，也可以创建自己的主题。
- 通过扩展添加语言支持、表格编辑器、PDF 查看器等功能。

### Remote Companion

用手机扫描二维码完成配对，就可以查看智能体的回复、批准操作和开始新对话。此功能默认关闭，在你自己的网络中运行。详见 [Remote Companion 指南](docs/remote-companion.md)（英文）。

此外还提供原生[手机应用（iPhone、iPad 和 Android）](https://edit.creso.dev/phone/)，支持连接多台计算机、Live 语音对话、语音听写和通知：iPhone / iPad 版可在 [App Store](https://apps.apple.com/app/id6852706717) 免费下载（中国大陆地区暂不可用）；Android 版正在 Google Play 开放测试，任何人都可以[加入测试群组](https://groups.google.com/g/cresoedit-android-testers/about)后[前往 Google Play 安装](https://play.google.com/apps/testing/dev.creso.edit)（[说明](docs/user/remote-companion.md#get-the-android-app-as-a-tester)）。

## 安装

安装包可以从[下载页面](https://edit.creso.dev/download/)或 [GitHub Releases](https://github.com/cresohq/cresoedit/releases/latest) 获取。

### macOS

需要 Apple 芯片和 macOS 13 或更高版本。

```sh
brew install --cask cresohq/tap/cresoedit
```

也可以下载 ZIP 文件，解压后把 `CresoEdit.app` 移到“应用程序”文件夹。

### Linux

支持 x86_64 和 aarch64，以及 Wayland 和 X11。需要 glibc 2.39 或更高版本，以及支持 Vulkan 或 OpenGL ES 的显卡驱动。

| 安装包 | 安装方法 |
| --- | --- |
| AppImage | 运行 `chmod +x CresoEdit-*.AppImage`，然后启动该文件 |
| `.deb`（Debian、Ubuntu 等） | `sudo apt install ./cresoedit_*.deb` |
| `.pkg.tar.zst`（Arch 等） | `sudo pacman -U ./cresoedit-*.pkg.tar.zst` |
| `.tar.gz` | `tar -xzf cresoedit-*.tar.gz -C ~/.local --strip-components=1`，然后运行 `~/.local/bin/cresoedit` |

### Windows

支持 Windows x64。可以使用安装程序（`setup.exe`），也可以使用免安装的 ZIP，两者都不需要管理员权限。

安装包目前没有发布者证书，因此 SmartScreen 可能会显示警告。Windows 11 的智能应用控制（Smart App Control）可能会完全阻止 CresoEdit 运行。关闭它会降低整台电脑的保护，如果不确定，请保持开启。更多说明见[官网](https://edit.creso.dev/windows/)（英文）。

使用 Git 面板需要安装 [Git for Windows](https://git-scm.com/downloads/win)。

### 终端命令 `cresocli`

`cresocli` 可以在 macOS、Linux 和 Windows 的终端中与智能体对话，不需要 CresoEdit 应用或图形界面，例如通过 SSH 使用。可以在应用的“设置 → 应用 → 终端命令”中安装，用 `brew install cresohq/tap/cresocli` 安装，或下载安装包，详见 [cresocli 文档](docs/user/cli.md)（英文）。

## 隐私

CresoEdit **没有遥测或数据分析**，崩溃报告只保存在你的电脑上。检查更新、下载扩展、使用智能体等功能需要联网；发送给智能体的消息会由对应的 CLI 发送到你选择的服务商。所有网络连接都列在[官网](https://edit.creso.dev/privacy-first/)（英文）上。

## 反馈与参与

- 遇到问题，包括中文输入法、中文显示或换行问题，请[提交 issue](https://github.com/cresohq/cresoedit/issues/new)，中文或英文都可以。请注明操作系统、CresoEdit 版本和使用的输入法。
- 其他问题和想法可以发到[讨论区](https://github.com/cresohq/cresoedit/discussions)。
- 参与开发或从源码构建，请阅读 [CONTRIBUTING.md](CONTRIBUTING.md)（英文）。

## 许可证

CresoEdit 是自由软件，采用 [GNU 通用公共许可证第 3 版或更高版本](LICENSE)。扩展 SDK 采用 MIT 或 Apache-2.0 许可证，可任选其一。手机应用（[`mobile/`](mobile/README.md)）同样采用 GPL，并附有允许通过应用商店分发的[附加许可](mobile/LICENSE)。
