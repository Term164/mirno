# Licences of others

What Mirno and its website ship that others wrote, under which licences, and what that asks of us. This is a technical review by the people who build Mirno. It is not legal advice, and a lawyer has not read it.

## Result

Nothing that ships stands in the way of MIT source code or of paid official builds. There is no part under the GPL, LGPL or AGPL, and none without a licence.

| Licence of the part                                    | What it asks                            | How it is met                                                            |
| ------------------------------------------------------ | --------------------------------------- | ------------------------------------------------------------------------ |
| MIT, ISC, BSD-3-Clause, Zlib, Unicode-3.0              | The notice and the text go with the app | `THIRD_PARTY_NOTICES.txt`                                                |
| Apache-2.0                                             | The text, and any `NOTICE` file         | The same file. Apache ECharts and sqlparser bring a notice               |
| MPL-2.0: `cssparser`, `selectors` and three small ones | Where the source of these files is      | The notices link the exact version. We did not change them               |
| OFL-1.1: Inter, DM Sans and JetBrains Mono             | The text goes with the fonts            | The same file. The fonts are never sold on their own                     |
| CDLA-Permissive-2.0: the root certificates             | The text goes with the data             | The same file                                                            |
| Public domain: SQLite                                  | Nothing                                 | It is named                                                              |
| BSD-3-Clause: Microsoft's WebView2 loader, on Windows  | The notice and the text go with the app | The same file. It lies inside a Rust package that does not say so itself |

A changed file under MPL-2.0 would have to be published. So such a part is replaced or used as it is, never patched in private.

## How it stays true

- `pnpm licenses:generate` writes [`THIRD_PARTY_NOTICES.txt`](../THIRD_PARTY_NOTICES.txt). It asks Cargo what is in the programs on macOS, Windows and Linux, and Vite what is in the windows. Tools that only build or test Mirno are not in it.
- `pnpm licenses:check` runs with `pnpm verify`. It fails when the file is not current, when a licence is not in `config/licenses.json`, when a part comes without the text of its licence, and when an exception there is no longer needed.
- Some packages leave the text of their licence out. It was taken from the project of each and is in `config/licenses/`.
- Code that lies inside another package is listed by hand under `compiledIn`, with the version it was read in. The check fails when that version changes, so that somebody looks again.
- The colours of the Catppuccin themes are its palette (MIT), copied into `packages/views/src/theme/catppuccin.ts`. They are listed under `compiledIn` too, with that file. The check fails when the file names another version of the palette, or is gone.
- The app shows the file in Settings, under About. A packaged app also has it as a file, next to Mirno's own licence.

## Before a package is made

- **Linux.** Mirno uses GTK, WebKitGTK and D-Bus of the system. They are under the LGPL and other licences, and a `.deb` or `.rpm` does not contain them. An AppImage does, and then their terms apply to us. Decide this with the packaging.
- **D-Bus.** The build feature that compiles `libdbus` in is refused by the check. Its licence is AFL-2.1 or GPL-2.0.
- **Windows.** The programs contain Microsoft's C runtime, as those of most Rust projects do. The licence of Visual Studio lets a program contain it, also an open-source one. It also asks the maker to have users agree to terms that protect that code, and the MIT licence has no such words. Whether that matters for a runtime that is compiled in is a question for a lawyer. The setup program fetches WebView2 from Microsoft when it is missing, and does not contain it.

## For the owner and a lawyer

- The terms of the paid official builds. Nothing here sets them, and the app does not state any.
- The terms of Anthropic for running Claude Code in a product, and of OpenAI for Codex. Mirno ships neither program and no logo of theirs, but starts the one that is installed.
- The name Mirno and its mark, before they are used for a release.
