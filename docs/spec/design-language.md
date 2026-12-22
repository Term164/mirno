# Mirno / Brand and design language

Version 1.0 · 22 December 2026 · Desktop, website, embedded views and documentation

**Use this as the design contract.** Read alongside the implementation brief. Mirno supersedes the Rowhelm working name on all new user-facing surfaces. The engineering brief governs capabilities, authorization and recovery. This guide governs how people encounter them. If a design implies an unsupported action, remove the action. Never weaken a safeguard to match a mockup. The companion visual plates show proposed design examples using fictional data.

## 01 / Name and character

**Mirno** is Slovenian for “calmly” or “in a calm way.” Say **MEER-no**. This is a pronunciation cue for the brand. Welcome variations. In prose, write Mirno. The wordmark, executable and package names use lowercase `mirno`. Keep the name intact in translations. Use “Mirno for T3 Code” for the integration. Use the connected agent’s real name in conversations. Mirno owns the workspace and the review experience.

The name comes from a familiar moment. You have the right SQL open, two very similar connections, and your finger above Enter. You look up to check which database will change. **Design for that glance.** It should take one look to know where you are, what will happen and whether anything has happened yet.

Mirno’s visual reference is the Adriatic early in the morning. Dark water, warm stone, a sliver of apricot light and a horizon you can follow across the page. These appear in the colors, the mark and one thin rule. Keep the product free of scenery. A developer in a hurry should experience the idea through the placement of information.

### Positioning

| Decision | Direction |
|---|---|
| First audience | Developers who alternate between a local database, a staging environment and production while working with coding agents |
| Category | Open-source desktop database client for developers and their agents |
| Main benefit | Ask a question, inspect the evidence and decide what changes |
| Proof | Visible SQL, persistent target labels, separate reader privileges, specific approval and a recovery status for each eligible change |
| Personality | A steady colleague who remembers the details, speaks plainly and knows when to be quiet |
| Main line | **Make production less scary.** |
| Product descriptor | Explore PostgreSQL, MySQL and SQLite with the coding agent you already use. |
| Secondary line | **See the SQL. Decide what changes.** |

**Short origin story for About or the README**

> Mirno means “calmly” in Slovenian. We named it after the feeling we wanted when opening a production database. You can ask a question in plain English, follow the answer back to the SQL and see exactly which rows a proposed change would touch.

Use the origin story once per surface. An early build should describe the intended workflow in future tense. Do not invent founder anecdotes, adoption numbers or endorsements. Use mirno.dev as a candidate address only. Keep URLs, repository owner and signing identifiers configurable until verified.

## 02 / The visual signature

### Mark and wordmark

The proposed mark is a low sun above two still waterlines. The upper line is split around the sun. The lower line is uninterrupted. It evokes a pause before execution. Use the geometric construction below as an editable concept. Optical tuning, small-size exports and trademark review precede a final identity release.

```svg
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" fill="none">
  <path d="M9 17a7 7 0 0 1 14 0Z" fill="#FFA674"/>
  <path d="M3 17h3m20 0h3M3 23h26" stroke="currentColor"
        stroke-width="2.6" stroke-linecap="round"/>
</svg>
```

On light surfaces use ink lines and replace the apricot with burnt orange #B3451F. On deep water use warm-white lines and apricot. For monochrome fill the sun with currentColor. At 16 px drop the two short side strokes and snap the baseline to a full pixel. Use a dark water field for the desktop icon, respect platform masks and test against both wallpapers. No text inside the icon.

Set the lowercase wordmark in DM Sans Bold with −0.055em tracking. Mark box equals 1.15 times the wordmark font size. Gap 0.18em. Leave half a mark width clear on all sides. Use the full lockup in website navigation and About, the mark alone in compact app chrome. Never repeat it in each message. Never use the sun as a success or risk indicator.

### Color tokens

Treat these values as the initial shared theme. Components consume semantic names. A blank chart, muted timestamp or disabled control must still be understandable. Test actual rendered pairs, including hover and focus.

| CSS suffix after --mirno- | Light | Dark | Purpose |
|---|---|---|---|
| canvas | #F6F5EF | #101E21 | Window and site background |
| surface | #FFFEFA | #15282C | Editor, raised views and menus |
| rail | #EEEFE9 | #122327 | Secondary panes |
| ink | #142F33 | #F4F4EB | Primary text |
| muted | #526569 | #ACC0BF | Secondary text |
| rule | #D4DBD6 | #30474B | Decorative separators |
| edge | #6C7E7C | #799492 | Control outlines when needed for recognition |
| accent | #00665D | #78DDC4 | Selected text, links and focus |
| on-accent | #FFFFFF | #102528 | Filled action label |
| selected | #D7EEE6 | #204740 | Current thread or selection |
| sun | #B3451F | #FFA674 | Brand illustration only |
| production | #AA3037 | #FF9692 | Production target and destructive action |
| review | #835205 | #F5C674 | Pending review or stale data |
| info | #315D9D | #9CC4FF | Sandbox and informational states |
| success | #246648 | #8DDFAB | Confirmed completion |

The site’s dark hero and the app’s dark theme share the same family. Deep water #102528 is the fixed hero field. In the app use quiet flat surfaces separated by 1 px rules. A production connection gets a lock, text and a small red accent, never a full red window. Keep red for the target or destructive action. A query returning zero rows is a neutral result.

### Type, geometry and motion

| Role | Face | Size / line height | Notes |
|---|---|---|---|
| Site headline | DM Sans Bold | clamp(40px, 6vw, 80px) / 1.02 | −0.055em, two lines maximum on desktop |
| Section heading | DM Sans Bold | 32–46 px / 1.1 | −0.035em |
| Website body | Inter Regular | 18 / 28 px | Up to 62 characters per line |
| App heading | Inter Bold | 16 / 22 px | Sentence case |
| UI / grid | Inter Regular | 13 / 20 px | Tabular numbers, 14 px comfortable mode |
| Chat | Inter Regular | 14 / 22 px | Max 68 characters per line |
| SQL, IDs, timings | System monospace | 13 / 21 px | Prefer ui-monospace, SFMono-Regular, Consolas, Liberation Mono |
| Metadata | Inter Regular | 12 / 16 px | Use only for secondary information |

Self-host licensed fonts and include notices. Bundle the app fonts for offline use. Use spacing steps 4, 8, 12, 16, 24, 32, 48, 64, 96 px. Controls use 6 px corners, panels 8 px when floating, marketing frames 12 px. Docked panels meet edge to edge. Reserve shadows for floating menus and dialogs. Use Lucide outline icons at 16 px with consistent strokes. Give icon-only buttons accessible names and tooltips.

Use 100 ms for hover, 160 ms for a pane and 200 ms for a chart reveal. Animate opacity or short translations only. Respect reduced motion. Streaming updates must never move a confirmation button under the pointer. No typewriter imitation, pulsing production badges, animated backgrounds or confetti.

## 03 / Desktop composition

### A stable frame

At 1440 × 900 use a 44 px top bar, 24 px status bar, 240 px left rail, flexible 840 px workspace and 360 px agent pane. Resize with keyboard-operable splitters. Keep the center at least 560 px wide. Collapse the agent below 1160 px and the rail below 820 px unless a saved layout fits. A hidden panel reopens as an overlay without covering the target of an approval. At small sizes put review in a full-window view with a sticky target and actions.

1. **Left.** Project selector, New thread, Threads / Explorer / Saved switcher, then pinned and recent threads. Use one-line titles. A selected item has a restrained teal wash. Explorer uses indentation and disclosure arrows for schemas, tables and columns. Keep settings at the bottom.
2. **Center.** Active tab target and permission above the working area. Show SQL and results together by default. Allow resizing. Keep Table, Chart and Explain in a single view switcher. Place elapsed time, row count and partial-result warnings beside the result. A click on a source query opens the exact version that produced it.
3. **Right.** Agent identity, conversation and a bottom-aligned composer. User prompts get one quiet inset surface. Agent replies are plain text. Collapse tool details into verbs with counts, such as “Read 3 table definitions”. Keep executed SQL one click away. The composer shows target, attachments and what will be sent externally. Put Stop where Send was while running.
4. **Bottom.** Session, transaction and connection health plus query timing. Critical information always appears near the affected control too.

The environment selected for new tabs may differ from the visible tab. Name both when they differ. Example “New tabs · Local” in the project picker and “Production · Read only” above the open query. The run control uses the pinned tab’s target. Offer “Copy to Local” and create an unexecuted copy. Never switch implicitly.

### Target grammar

| Target | Icon / tone | Required example |
|---|---|---|
| Local | Laptop / accent | Local · Review changes |
| Sandbox | Flask / info | Sandbox · Review changes |
| Production dump | Archive / review | Production dump · 18 Dec snapshot |
| Production | Lock / production | Production · Read only |
| Unclassified | Shield question / review | Unknown · Restricted |

Treat the environment name and current permission as separate fields. A dump may contain sensitive data. Use the full word Production wherever execution is possible. Keep identifiers left-aligned even when numeric. Right-align quantities. Make NULL visually distinct from an empty string. Preserve precision. A bold line and a text label identify truncation. Avoid zebra striping unless testing shows a benefit.

### Example investigation

The sample project is Lumen. Use fictitious data across the site, in tests and in T3 Code. A user asks “Which country gained the most signups last week?” Compare two complete Monday–Sunday periods in UTC. Slovenia went from 48 to 67, Italy from 36 to 41 and Austria from 24 to 21. The result is “Slovenia gained 19 signups, from 48 to 67.” Label the measure as absolute change. Show the date range. If other countries were excluded, name the filter.

Use a sorted horizontal bar chart for category comparisons and a line for time. Use direct labels, an accessible summary and a table alternative. The first series uses accent, the second info, the third review with distinct patterns or markers. Show negative values with a sign and a baseline. No decorative curves or abbreviated axes that hide the change. Every result offers SQL, target, time and a clear way to rerun.

### The moment of approval

The AI may draft. Only the trusted desktop review can authorize. Keep the reading connection labeled read-only while a separate one-time writer is proposed. Begin the review with the target, exact count and action, then show SQL, fixed keys, old and new values, recovery coverage, expiry and warnings. Default focus goes to Cancel. A shortcut for running a query never approves a change.

**Example review copy**

> Update 3 accounts in Production?  
> Lumen / core / accounts  
> Change status from active to inactive for IDs 104, 118 and 203.  
> Revert is available for seven days if these rows remain unchanged.  
> No changes have been made.

Actions in order are **Cancel**, **Test on dump** when available, and **Approve 3 updates once**. Use the production tone for the final action. An ineligible operation offers “View reason” or “Export proposal” where permitted. Do not show a reassuring green check before commit.

| State | Copy | Next action |
|---|---|---|
| Preview expired | This preview expired. Fetch current values before approving. | Refresh preview |
| Concurrent edit | Account 118 changed since review. No rows were updated. | Compare changes |
| Uncertain commit | The connection closed during commit. The outcome is unknown. | Check outcome |
| Saved | Updated 3 accounts in Production. | View receipt |
| Revert conflict | Account 118 changed after this update. Revert paused. | Review conflict |
| No matching rows | No signups matched these dates. | Edit dates |

Only use the no-write claim when rollback or non-execution is confirmed. Use Discard for a local draft, Rollback for an open transaction, Revert for a reviewed inverse and Restore for a backup. Never promise universal undo. Keep facts visible until dismissed.

### Embedded T3 Code view

Use the host theme and shared result components. Display target, metric or grid, SQL disclosure and “Open in Mirno”. At narrow widths stack metadata and keep horizontal scrolling inside the grid. Inactive hosts get a safe text summary and a handoff. No external approval buttons. Never include a result in host-visible content unless authorized for that destination.

## 04 / Website direction

Build the website as a product demonstration. Use semantic HTML, responsive CSS and the same Svelte views with static fixtures where useful. Do not load an agent, real database or desktop bridge. Use the dark sea hero, warm light reading sections and a single recurring horizon rule. Wide margins on the site let the dense product screenshot breathe.

| Order | Content and layout |
|---|---|
| 1 · Navigation | Mark and wordmark left. Docs, GitHub and Download right. On mobile keep the wordmark and primary action visible. |
| 2 · Hero | Left-aligned headline, short explanation and two actions. A low sun and thin horizon occupy the open area on the right. Show the top of a real workspace immediately below. |
| 3 · Evidence | One interactive example using the Lumen question. Switch between Table, Chart and SQL without moving the surrounding page. Label it “Sample data”. |
| 4 · Review | “Three rows. One decision.” Show the preview changing into a receipt. Explain that a later edit can block a revert. Never execute real SQL. |
| 5 · Existing workflow | Explain local Codex and Claude Code support, T3 handoff, manual offline work and the difference between a local CLI and remote inference. |
| 6 · Availability | Show verified platform builds, checksums, source and license information. Describe personal and commercial binary terms separately once finalized. |
| 7 · Footer | One sentence on the Slovenian name, links to docs, repository, security, privacy, license and releases. |

**Proposed launch copy, conditional on shipped features**

> Make production less scary.  
> Ask questions about your database with Claude Code or Codex. See the SQL, explore the results and review each proposed production update before it runs.

Primary action **Download for macOS** or the verified detected platform. Secondary **View on GitHub**. Always show **All platforms**. Before binaries exist use **View on GitHub** and **Read the build guide** if those destinations are public. Hide unavailable links. Never invent stars, testimonials, badges or release status.

Desktop content is capped at 1200 px with 48 px gutters. At 768–1023 px use 32 px gutters and stack explanatory text above examples. Below 768 px use 20 px gutters, a 40–48 px headline and a cropped detail of the target and results. Provide the full screenshot separately. Avoid shrinking an entire desktop screen to phone width. Use responsive images, reserved aspect ratios and no autoplay. Keep the first render useful without JavaScript.

## 05 / Voice, delivery and review

Use short sentences and real nouns. Prefer “Read 3 tables” to “Analyzing your data”. Say “Send 5 masked rows to Claude?” before sharing. Tell people which data is missing when an answer is uncertain. A little dry humor is welcome in an empty sample project. Never joke about permissions, data loss, billing or failures. Avoid claims like “100% safe”, “all data stays local” or “always reversible”.

### Handoff to engineering

- Keep shared CSS variables in packages/views/theme and the editable mark in a shared brand directory. Provide light, dark and monochrome variants. Use typed props for target identity, permission, recovery and freshness. These states come from the engine.
- Build fixtures first for investigation, preview, conflict and unknown outcome. Reuse the read-only components on the marketing site and in MCP Apps. Keep execution and privileged controls out of those bundles.
- Use the visual plates for proportions and character. Literal fixture text can change. Protect target placement, truthful language and review semantics. Keep the old implementation file discoverable until references are migrated.
- Before shipping, compare screenshots at 1440 × 900, 1280 × 800 and 960 × 720 for desktop, 360, 768 and 1440 px for web, and a 320 px embedded view. Include dark and light, long translated labels, 200% zoom, keyboard navigation, reduced motion and missing-provider states.
- Require 4.5:1 contrast for normal text and 3:1 for large text and meaningful control boundaries. Provide visible 2 px focus rings, keyboard-accessible tooltips, announced query completion and a table equivalent for charts. Aim for 44 px touch controls on the site and at least 24 px hit areas in dense desktop chrome.
- Run a glance test with five developers. Show a production preview for five seconds. Ask which database, how many rows, whether it has run and what recovery is possible. If anyone thinks a draft has already executed or mistakes production for local, revise before release.

**Final design question** — Can a developer explain what Mirno is about to do before they press Enter?
