# 术语表 / Glossary (zh-CN)

Fixed terms, so that every file says the same thing. Where VS Code's Simplified Chinese language
pack has an established term, use it. Corrections by native speakers are welcome.

## Style

- Short and neutral, like the interface of VS Code or JetBrains. Buttons and menu items are verbs
  without 请 (`保存`, `打开文件`). Address the user as 你, never 您, and only when needed.
- Full-width punctuation in sentences: `，。：；？！（）“”`. No full stop after a label, button, menu
  item, or heading; a sentence keeps it when English has one. `…` stays `…`. ` · ` stays.
- A space between Chinese and Latin letters, digits, or a placeholder: `在 Finder 中显示`,
  `已删除 {count} 个文件`. No space next to full-width punctuation.
- Keep as they are: placeholders, text in backticks, shortcuts, commands, file names, paths,
  configuration keys, URLs, `→`.
- Settings paths use the translated page names, quoted in a sentence: `在“设置 → 提供商”中`.
- Measure words: 个 (files, chats, extensions), 条 (messages, results), 次 (commits, runs).

## Not translated

CresoEdit, Creso Pilot, Remote Companion, GitHub, Git, Codex, Claude, Cursor, Copilot, Finder, Dock
(macOS), CLI, MCP, SSH, API, PR, Issue, Actions, Token, diff (as a Git term), Markdown, Prettier,
EditorConfig, Whisper, Fish, theme names, model names.

## Terms

| English | 中文 |
|---|---|
| Accept Current / Incoming / Both | 采用当前更改 / 采用传入的更改 / 保留双方更改 |
| account | 账号 |
| add-on, extension | 扩展 |
| agent | 智能体 |
| agent dock / agent panel | 智能体面板 |
| agent view / editor view (the two views of a window) | 智能体视图 / 编辑器视图 |
| all projects (the overview) | 所有项目 |
| appearance | 外观 |
| approve, approval | 批准 |
| archive (chat) | 归档 |
| attachment | 附件 |
| background task | 后台任务 |
| base branch | 基础分支 |
| blame | Blame（逐行追溯） — in short labels 追溯 |
| bookmark | 书签 |
| branch | 分支 |
| click | 单击 |
| computer | 计算机 |
| caret, cursor | 光标 |
| chat | 对话 |
| commit (noun, verb) | 提交 |
| commit message | 提交信息 |
| completion | 补全 |
| conflict | 冲突 |
| delegate, delegation | 委派 |
| diff | diff；“差异” in sentences |
| discard changes | 放弃更改 |
| editor | 编辑器 |
| environment variable | 环境变量 |
| explorer, file tree | 资源管理器，文件树 |
| fetch / pull / push | 抓取 / 拉取 / 推送 |
| find / replace | 查找 / 替换 |
| fold | 折叠 |
| formatter, format | 格式化工具，格式化 |
| full auto | 全自动 |
| gutter | 行号栏 |
| handoff | 交接 |
| host (SSH) | 主机 |
| hunk | 更改块 |
| inline edit | 行内编辑 |
| issue (GitHub) | Issue |
| label (GitHub) | 标签 |
| language pack | 语言包 |
| line ending | 行尾符 |
| local history | 本地历史 |
| merge | 合并 |
| minimap | 缩略图 |
| model | 模型 |
| onboarding, Welcome | 欢迎 |
| outline | 大纲 |
| pane | 窗格 |
| panel | 面板 |
| permission | 权限 |
| pin | 固定 |
| plan (agent) | 计划 |
| profile (account) | 配置 |
| Git profile | Git 身份 |
| project | 项目 |
| prompt (to an agent) | 提示词；a sent message: 消息 |
| provider | 提供商 |
| pull request | 拉取请求；PR in short labels |
| queue | 队列；queued 已排队 |
| Quick Open | 快速打开 |
| read-only | 只读 |
| rebase | 变基 |
| rewind (chat) | 回退 |
| repository | 仓库 |
| reset (usage limit) | 重置 |
| routine | 例行任务 |
| run (Pilot, routine, workflow) | 运行 |
| scheduled | 已计划 |
| settings | 设置 |
| shortcut, keybinding | 快捷键 |
| sidebar | 侧边栏 |
| sign in / sign out | 登录 / 退出登录 |
| secret | 机密 |
| skill | 技能 |
| snippet | 代码片段 |
| soft wrap | 自动换行 |
| staged / unstaged; stage / unstage | 已暂存 / 未暂存；暂存 / 取消暂存 |
| stash | 储藏 |
| status bar | 状态栏 |
| subagent | 子智能体 |
| steer (a running turn) | 引导 |
| symbol | 符号 |
| tab | 标签页；the character: 制表符 |
| task | 任务 |
| template | 模板 |
| terminal | 终端 |
| theme | 主题 |
| thinking level, effort | 思考强度 |
| toast, notice | 通知 |
| tool (agent) | 工具 |
| trust | 信任 |
| turn (agent) | 轮次；this turn 本轮 |
| undo / redo | 撤销 / 重做 |
| untracked | 未跟踪 |
| update | 更新 |
| usage, usage limit | 用量，用量上限 |
| wake up (scheduled) | 唤醒 |
| whitespace | 空白字符 |
| window | 窗口 |
| working tree (Git) | 工作区 |
| worktree | 工作树 |
| zoom | 缩放 |

## Names of the settings pages

Taken from `settings.toml`; every mention elsewhere uses the same name.

| English | 中文 |
|---|---|
| Application | 应用 |
| Appearance | 外观 |
| Editor | 编辑器 |
| Files & Folders | 文件和文件夹 |
| Terminal | 终端 |
| Git & GitHub | Git 和 GitHub |
| Agents | 智能体 |
| Providers | 提供商 |
| Extensions | 扩展 |
| Speech | 语音 |
| Shortcuts, Keyboard Shortcuts | 快捷键 |
| Local History | 本地历史 |
| Routines | 例行任务 |
| Delegation | 委派 |
| Skills | 技能 |
| Snippets | 代码片段 |
| MCP Servers | MCP 服务器 |
| Updates | 更新 |
| Language Tools | 语言工具 |
| Global Instructions | 全局指令 |
| Environments | 环境 |
