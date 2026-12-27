# Themes

How Mirno's colours and its code font are chosen, which themes come with it, and how to add one of your own.

## Choosing

Settings, Appearance has three choices.

- **Mode**: match the system, light, or dark.
- **Light theme**: what Mirno looks like when the mode is light.
- **Dark theme**: what it looks like when the mode is dark.

With "Match system", Mirno changes between your two themes when the system does. The review window and the connection window follow at once.

Mirno comes with six themes: Mirno Light and Mirno Dark, and the four flavours of [Catppuccin](https://github.com/catppuccin/palette): Latte, which is light, and Frappé, Macchiato and Mocha, which are dark.

The choice is kept on this device. A saved theme that is no longer there falls back to Mirno's own.

## The code font

SQL, names, values and timings are drawn in [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono), which comes with Mirno. **Code font** in the same place has these choices:

- **The font**: JetBrains Mono, the font of the system, or a code font that the system has, such as Menlo or Consolas.
- **Add a font…**: a TTF, OTF, WOFF or WOFF2 file of up to 16 MB. Mirno keeps a copy, and one font at a time. A collection (TTC) cannot be read.
- **Size**: for SQL. Tables keep their size, which **Density** sets.
- **Join symbols**: draws != and >= as one symbol where you write SQL, if the font can. It is off at first. Everywhere else you see each character as it is.

A font that you installed only for yourself is not in the list, because the Mac does not show it to Mirno's window. Add its file instead. On a Mac it is in `~/Library/Fonts`. Choose the regular weight. Mirno draws bold and slanted text from it.

Two rules apply to a font from a file. All its letters need the same width, or plans would not line up. And Mirno keeps JetBrains Mono where you compare letter by letter: a change to review, a receipt, a request for access, and the whole connection window with the fingerprint of a server. A font can draw any letter as any other.

## Your own theme

A theme is a JSON file with a name, a kind and colours. It holds nothing else.

1. In Settings, Appearance, choose **Copy light theme** or **Copy dark theme**. The theme that is chosen for that kind is copied as JSON.
2. Paste it into a new file, for example `evening.json`. Change the name and the colours.
3. Choose **Add from file…** and pick the file.

The theme is added and becomes the theme for its kind. The × beside a theme of your own removes it. Mirno keeps a copy of the file's content, so the file itself can be moved or deleted.

Mirno copies the JSON and does not write the file. The window has no right to write files, and it stays that way.

### The format

```json
{
  "mirnoTheme": 1,
  "name": "Evening",
  "kind": "dark",
  "colors": {
    "canvas": "#1b1a17",
    "surface": "#24221e",
    "rail": "#161512",
    "ink": "#f1ead9",
    "muted": "#b9b09c",
    "rule": "#3a372f",
    "edge": "#8f8672",
    "accent": "#8fd3c0",
    "on-accent": "#10201c",
    "selected": "#2c3a35",
    "sun": "#ffa674",
    "production": "#ff9a8f",
    "on-production": "#3a1013",
    "review": "#e9d27a",
    "info": "#9cc4ff",
    "success": "#9fd89a"
  },
  "syntax": {
    "string": "#9fd89a",
    "number": "#e9d27a"
  }
}
```

| Part         | What it is                                                                       |
| ------------ | -------------------------------------------------------------------------------- |
| `mirnoTheme` | The version of the format. Always `1`.                                           |
| `name`       | What Settings shows. Up to 40 characters. Two themes cannot share a name.        |
| `kind`       | `"light"` or `"dark"`. It decides which of the two lists the theme joins.        |
| `colors`     | All sixteen colours below. Each is `#` and six hexadecimal digits.               |
| `syntax`     | Optional. Colours for SQL. A part that is left out takes the colour named below. |

| Colour          | Where it is used                                                   |
| --------------- | ------------------------------------------------------------------ |
| `canvas`        | The ground of the window, behind the editor and the results.       |
| `surface`       | Panels, tables, dialogs, fields and menus.                         |
| `rail`          | The project pane on the left and the status bar.                   |
| `ink`           | Text.                                                              |
| `muted`         | Quieter text: labels, notes, NULL, comments.                       |
| `rule`          | Lines between rows and panes. Decoration only.                     |
| `edge`          | The outline of a button, a field or a checkbox.                    |
| `accent`        | The main button, links, the chosen tab, the focus ring, and Local. |
| `on-accent`     | Text on a button filled with `accent`.                             |
| `selected`      | The ground of chosen rows and cells.                               |
| `sun`           | The sun in Mirno's mark. Never text.                               |
| `production`    | Production, errors, and the button that approves a change there.   |
| `on-production` | Text on a button filled with `production`.                         |
| `review`        | Waiting for review, warnings, and a copy of Production.            |
| `info`          | Notes, and Staging and Sandbox.                                    |
| `success`       | Done, saved, connected.                                            |

| Part of SQL | In `syntax` | Without it |
| ----------- | ----------- | ---------- |
| Keywords    | `keyword`   | `accent`   |
| Text        | `string`    | `info`     |
| Numbers     | `number`    | `review`   |
| Comments    | `comment`   | `muted`    |
| Types       | `type`      | `ink`      |
| Operators   | `operator`  | `muted`    |

Hover, the head of a table and the pale ground of a notice are mixed from these colours. A theme does not set them.

### What Mirno refuses

A theme file comes from somewhere else, so Mirno reads it strictly.

- The file is at most 16 KB, and Mirno keeps at most 12 themes of your own.
- Any part or colour that is not in the tables above is refused. So is a value that is not `#` and six digits: no colour names, no `rgb()`, no CSS.
- The name is shown as plain text. A name with characters that cannot be shown is refused.

Then the colours are checked, with the same function that checks the themes Mirno comes with. Safety does not depend on a theme, so a theme that hides where a query runs is not added.

- **Text can be read.** `ink`, `muted`, the five colours with a meaning (`accent`, `production`, `review`, `info`, `success`) and every colour in `syntax` need a contrast of 4.5:1 on each ground they stand on: the three surfaces, a selection, a hovered row, the head of a table and the pale ground of a notice.
- **Buttons can be read.** `on-accent` on `accent` and `on-production` on `production` need 4.5:1.
- **Controls can be found.** `edge` needs 3:1 on each of those grounds.
- **Production looks like nothing else.** `production` must differ clearly from `accent`, `review`, `info` and `success`. `accent`, `review` and `info` must differ from each other.
- **The kind is true.** A light theme has dark text on a light ground, and a dark theme the opposite.

A refusal names the colour and the ground, for example "review on canvas has a contrast of 4.0:1. Text needs 4.5:1." Change that colour in the file and add it again.

Colour is never the only sign in Mirno. Production also has its name, a lock and a frame, in every theme.

## For developers

- A theme is a `Theme` in `packages/views/src/theme/model.ts`. The themes that come with Mirno are in `mirno.ts` and `catppuccin.ts` beside it.
- Components use only the tokens, such as `var(--mirno-surface)`. `colors.css` holds Mirno's own two themes and is written from `mirno.ts` by `packages/views/test/theme-css.test.ts`. Run `pnpm --filter @mirno/views exec vitest run -u theme-css` after a change to a value.
- Every other theme is set as properties on the root element by `prefs.apply()` in `apps/desktop/src/lib/prefs.svelte.ts`. `apps/desktop/public/theme-boot.js` does the same before the first frame, from a copy that `prefs` keeps for it.
- `themeProblems` in `check.ts` holds every pair. A new place where a colour stands on a new ground needs its pair there. The numbers are in `config/defaults.json` under `themes`.
- Where a Catppuccin colour fails a pair, its value is changed in lightness only, and the comment beside it gives the palette's value and the reason.
- The code font is `--mirno-font-mono`, and `codeFont` in `apps/desktop/src/lib/code-font.svelte.ts` sets it. The fonts of a system that are offered and the sizes are in `config/defaults.json` under `codeFont`.
- The view for other programs in `packages/mcp-view` follows its host and keeps Mirno's colours.
