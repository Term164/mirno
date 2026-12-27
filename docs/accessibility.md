# Accessibility

What Mirno does for people who use the keyboard, a screen reader or a large zoom, how that is tested, and what has not been tried.

## What is tested

`pnpm test` opens more than sixty states of the windows: every sample, each settings section, menus, the command palette, results, the cell editor, the maps, a followed row, the welcome, the review window and the connection window. Each one is opened on these screens:

| Screen                                 | Theme                                                  |
| -------------------------------------- | ------------------------------------------------------ |
| 1440 × 900                             | Light and dark, and each of the four Catppuccin themes |
| 960 × 720                              | Light                                                  |
| 720 × 450, which is 1440 × 900 at 200% | Dark                                                   |

On each screen a test fails when

- axe-core finds a problem with names, structure, contrast or the size of a target (WCAG 2.2 A and AA, and its best practices),
- the edge of a control has less than 3:1 contrast with what lies behind it,
- a control looks the same with and without the keyboard focus,
- a control lies outside the window where nothing scrolls to it, or the page is wider than its window,
- a table of results has no room for a row.

The colours themselves are checked without a window as well. `themeProblems` in `packages/views/src/theme/check.ts` holds every pair of a colour and the ground it is drawn on, and a test runs it on each theme that comes with Mirno. A theme from a file is refused by the same function. See [themes](themes.md).

Three of the states use names as long as Mirno accepts. Another test uses only the keyboard: it opens a tab, runs a query, hears that it finished, walks through the rows, reads the tooltip of an icon and resizes a pane.

`pnpm --filter @mirno/mcp-view render` runs axe-core on the view for other programs, at 320 px and 720 px in both themes.

The checks are in `apps/desktop/src/lib/testing/accessibility.ts` and the states in `scenes.ts` beside it. A new window or dialog needs a state there.

## Choices

- **The handles between panes are 9 px wide**, below the 24 px of every other target. A wider one would cover the scroll bar beside it. The arrow keys do the same as dragging.
- **A long name is cut, the environment never is.** "Production" and "Read only" always show in full. The whole name is in the tooltip.
- **A short window scrolls the editor and the results together**, so some rows always show.

## Not tried

- No one has used Mirno with VoiceOver, NVDA or Orca. The tests read what a screen reader would be told, not how it sounds.
- The tests run in Chromium. The macOS app draws with WebKit.
- Windows and its high-contrast themes.
