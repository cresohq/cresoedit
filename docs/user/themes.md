# Color themes

How to create your own color theme: where the file goes, the theme JSON format, the window, editor, and syntax colors, and what CresoEdit uses for values a theme leaves out. Picking a built-in theme is covered under "Themes and look" in the `getting-started` topic.

## Create a theme

1. Open **Settings → Appearance → Open themes folder**. It is the `themes` folder next to `config.toml` (`~/Library/Application Support/cresoedit/themes/` on macOS, `~/.config/cresoedit/themes/` on Linux).
2. Save a `.json` file there, for example `pulse-neon.json`. The quickest start is a copy of a built-in theme from [`crates/creso-ui/themes/`](../../crates/creso-ui/themes), such as `creso-espresso.json`, with your own colors.
3. Pick it with `⌘⇧K` (`Ctrl+Shift+K`). User themes carry a **User** badge in the picker.

CresoEdit watches the folder: saving the file updates the theme right away, also while it is active. A theme's id is the file name without `.json` (`pulse-neon`); a file with several themes gives each one the id `<file name>/<theme name>`. The `theme_id` setting stores that id. A user theme with the id of a built-in theme (for example `creso-one-dark.json`) replaces the built-in one.

A file is skipped as a whole, with a warning in the log, when it is not valid JSON or a value has the wrong shape: a `mode` or `category` that is not one of the listed words, a `terminal_ansi` list that is not 16 `#RRGGBB` colors, a bad color inside `highlight`, or a `font_weight` that is not a multiple of 100. Single bad colors in `colors` are replaced by their defaults instead.

Themes for the extension catalog use the same file format inside a theme package, with stricter checks at install; see "Color themes" in the `extension-api` topic.

## Theme file format

A file holds a theme set: an object with a `themes` array of one or more themes.

| Field | Required | Meaning |
|---|---|---|
| `name` (top level) | no | Name of the set. Not shown in the app. |
| `themes` | yes | List of themes in this file. |
| `themes[].name` | yes | Name shown in the theme picker. A theme with an empty name is skipped. |
| `themes[].mode` | recommended | `dark` or `light` (`light` when left out). Decides which defaults fill in missing values and which side **Toggle Light / Dark Theme** (`⌘⇧T`) treats it as. |
| `themes[].colors` | recommended | Window and UI colors ([Colors](#colors)). |
| `themes[].highlight` | recommended | Editor surface and syntax colors ([Editor colors](#editor-colors), [Syntax colors](#syntax-colors)). |
| `themes[].category` | no | Badge in the picker: `dark`, `light`, or `matte`. Defaults to the `mode`. |
| `themes[].active_tab_accent` | no | Color of the marker on the active editor tab. Defaults to `colors.ring`. |
| `themes[].terminal_ansi` | no | Exactly 16 `#RRGGBB` colors for the terminal: black, red, green, yellow, blue, magenta, cyan, white, then the bright versions in the same order. |

Every color is a `#RRGGBB` string, or `#RRGGBBAA` with an alpha value (`#e08a4b38` is about 22% opaque). Fonts, sizes, and corner radii in a theme file are ignored: the editor font is a setting of its own.

## Colors

`colors` uses dotted keys. These are the ones that shape most of the window.

| Key | Used for |
|---|---|
| `background`, `foreground` | Main window surface and text. |
| `border` | Dividers and outlines. |
| `muted.background`, `muted.foreground` | Quiet surfaces and secondary text (hints, inactive tab titles, line numbers, hint diagnostics). |
| `primary.background`, `primary.hover.background`, `primary.foreground` | Primary buttons and highlights; the text on them. |
| `secondary.background`, `secondary.hover.background`, `secondary.foreground` | Secondary buttons and hover surfaces, including hovered editor tabs. |
| `accent.background`, `accent.foreground` | Hovered and selected list rows. |
| `sidebar.background`, `sidebar.foreground`, `sidebar.border` | The sidebar. |
| `sidebar.accent.background`, `sidebar.accent.foreground` | Selected row in the sidebar. |
| `popover.background`, `popover.foreground` | Menus, popups, and dialogs. |
| `tab_bar.background` | The tab bar behind the editor tabs. |
| `tab.background` | Inactive editor tabs. Defaults to `tab_bar.background`. |
| `tab.active.background` | The active editor tab. |
| `tab.foreground`, `tab.active.foreground` | Titles of inactive and active editor tabs. Default to `muted.foreground` and `foreground`. The active tab of a pane without focus uses `tab.foreground`. |
| `status_bar.background` | The status bar. Defaults to `sidebar.background`. |
| `title_bar.background` | The control bar of the video and sound player. CresoEdit has no title bar: the top of the window uses `tab_bar.background` and `sidebar.background`. |
| `selection.background` | Text selection; use a color with alpha so the text stays readable. |
| `caret` | Text cursor. |
| `ring` | Focus ring, and the active tab marker without `active_tab_accent`. |
| `input.border` | Borders of text fields. |
| `link` | Link text. |
| `danger.background`, `warning.background`, `info.background`, `success.background` | Error, warning, info, and success states, including diagnostic underlines in the editor and the Git change marks in the gutter. |
| `scrollbar.thumb.background`, `list.hover.background`, `switch.background` | Scrollbar thumb, hovered list rows, switch track. |

## Editor colors

The editor surface is set under `highlight`, not under `colors`:

| Key | Used for |
|---|---|
| `editor.background` | Background of the text editor. Set it (the minimap uses `colors.background`); see [Missing values and defaults](#missing-values-and-defaults). |
| `editor.active_line.background` | Background of the line with the cursor. |
| `editor.gutter.background` | Background of the line number column. Defaults to `editor.background`. |
| `editor.invisible` | Whitespace markers. Defaults to `colors.muted.foreground`. |
| `editor.foreground`, `editor.line_number`, `editor.active_line_number` | Accepted for compatibility. Editor text and the active line number currently use `colors.foreground`, the other line numbers `colors.muted.foreground`. |
| `error`, `warning`, `info`, `hint`, `created`, `modified`, `deleted` | Accepted for compatibility; not used yet. Diagnostics and Git change marks use the `danger`, `warning`, `info`, and `success` colors under `colors`. |

## Syntax colors

`highlight.syntax` maps a token name to a style with any of `color`, `font_style` (`normal` or `italic`; `underline` is accepted but drawn as normal text), and `font_weight` (`100`, `200`, … `900`; `400` is regular, `700` bold):

```json
"syntax": {
  "comment": { "color": "#827266", "font_style": "italic" },
  "title": { "color": "#e08a4b", "font_weight": 700 }
}
```

Token names: `attribute`, `boolean`, `comment`, `comment_doc`, `constant`, `constructor`, `embedded`, `emphasis`, `emphasis.strong`, `enum`, `function`, `hint`, `keyword`, `label`, `link_text`, `link_uri`, `number`, `operator`, `predictive`, `preproc`, `primary`, `property`, `punctuation`, `punctuation.bracket`, `punctuation.delimiter`, `punctuation.list_marker`, `punctuation.special`, `string`, `string.escape`, `string.regex`, `string.special`, `string.special.symbol`, `tag`, `tag.doctype`, `text.code.span`, `text.literal`, `title`, `type`, `variable`, `variable.special`, `variant`.

A dotted name without its own entry uses the part before the first dot: without `string.escape`, escapes are drawn like `string`. Tokens without any style are drawn in `colors.foreground`. `title`, `emphasis`, `text.literal`, `text.code.span`, `link_text`, and `link_uri` color Markdown.

## Missing values and defaults

- **No `highlight` at all:** the editor background and all syntax colors come from Creso One Dark (`mode: dark`) or Creso Daylight (`mode: light`). A dark theme without `highlight` therefore shows a blue-gray editor (`#282c34`) with One Dark syntax colors, even when `colors.background` is near-black.
- **`highlight` without `editor.background`:** the editor background is derived from `colors.input.border` (dark themes) or `colors.background` (light themes), which rarely matches the rest of the theme. Set `editor.background`, usually to the same value as `colors.background`.
- **`highlight` without `syntax`, or with only some tokens:** the `highlight` object still replaces the default one as a whole, so token names you leave out are drawn in `colors.foreground`. List every token you care about.
- **Missing `colors` keys:** many keys follow another one (for example `sidebar.foreground` follows `foreground`, `caret` follows `primary.background`, `tab.active.background` follows `background`). Keys without such a link, among them `background`, `foreground`, `border`, `muted.background`, `primary.background`, and `secondary.background`, come from a neutral built-in dark or light palette. Set at least the keys in the [Colors](#colors) table.
- **No `terminal_ansi`:** the terminal uses the palette of Creso One Dark or Creso Daylight.
- **No `active_tab_accent`:** the active tab marker uses `colors.ring`.
- The phone starts with `active_tab_accent` or, if absent, `colors.ring`. It uses an opaque accent and checks for 3:1 contrast against both `sidebar.background` and `background`. If needed, it tries `caret` (blue in Creso One Dark), then `foreground`, then a contrasting fallback color. When no color can reach 3:1 on both backgrounds, it uses the gray with the best minimum contrast. This leaves the editor unchanged.

## Example

A complete dark theme. Save it as `pulse-neon.json` in the themes folder:

```json
{
  "name": "Pulse Neon",
  "themes": [
    {
      "name": "Pulse Neon",
      "mode": "dark",
      "colors": {
        "background": "#0b0912",
        "foreground": "#ece6ff",
        "border": "#241d36",
        "muted.background": "#16121f",
        "muted.foreground": "#8a80a8",
        "primary.background": "#ff3ea5",
        "primary.hover.background": "#ff66b9",
        "primary.foreground": "#12020b",
        "secondary.background": "#1a1526",
        "secondary.hover.background": "#251e36",
        "secondary.foreground": "#ddd5f5",
        "accent.background": "#ff3ea51f",
        "accent.foreground": "#ece6ff",
        "sidebar.background": "#08060e",
        "sidebar.foreground": "#ddd5f5",
        "sidebar.border": "#1d172b",
        "sidebar.accent.background": "#2a1f3d",
        "sidebar.accent.foreground": "#ffffff",
        "popover.background": "#120e1b",
        "popover.foreground": "#ece6ff",
        "tab_bar.background": "#08060e",
        "tab.background": "#08060e",
        "tab.foreground": "#8a80a8",
        "tab.active.background": "#0b0912",
        "tab.active.foreground": "#ffffff",
        "title_bar.background": "#08060e",
        "status_bar.background": "#08060e",
        "selection.background": "#ff3ea540",
        "caret": "#3ef0ff",
        "ring": "#ff3ea5",
        "input.border": "#2e2545",
        "link": "#3ef0ff",
        "danger.background": "#ff4d6d",
        "warning.background": "#ffd23e",
        "info.background": "#3ea8ff",
        "success.background": "#3effa0"
      },
      "highlight": {
        "editor.background": "#0b0912",
        "editor.active_line.background": "#1a1526b3",
        "syntax": {
          "comment": { "color": "#6b6288", "font_style": "italic" },
          "comment_doc": { "color": "#7d74a0", "font_style": "italic" },
          "keyword": { "color": "#ff3ea5" },
          "operator": { "color": "#ff8ad0" },
          "function": { "color": "#3ef0ff" },
          "string": { "color": "#3effa0" },
          "string.escape": { "color": "#ffd23e" },
          "number": { "color": "#ffd23e" },
          "boolean": { "color": "#ffd23e" },
          "constant": { "color": "#ff9b3e" },
          "type": { "color": "#b48cff" },
          "constructor": { "color": "#b48cff" },
          "property": { "color": "#c9bfff" },
          "variable": { "color": "#ece6ff" },
          "variable.special": { "color": "#ff3ea5" },
          "tag": { "color": "#ff3ea5" },
          "attribute": { "color": "#3ef0ff" },
          "punctuation": { "color": "#a59cc4" },
          "title": { "color": "#ff3ea5", "font_weight": 700 },
          "text.literal": { "color": "#3effa0" },
          "text.code.span": { "color": "#3ef0ff" },
          "link_text": { "color": "#3ef0ff" },
          "link_uri": { "color": "#b48cff" },
          "emphasis": { "font_style": "italic" },
          "emphasis.strong": { "font_weight": 700 }
        }
      },
      "terminal_ansi": [
        "#1a1526", "#ff4d6d", "#3effa0", "#ffd23e", "#3ea8ff", "#ff3ea5", "#3ef0ff", "#ddd5f5",
        "#4a4166", "#ff7a91", "#7dffbf", "#ffe27a", "#7cc4ff", "#ff7cc4", "#7ef5ff", "#ffffff"
      ],
      "active_tab_accent": "#ff3ea5"
    }
  ]
}
```
