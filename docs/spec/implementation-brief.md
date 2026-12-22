# Rowhelm — implementation brief for v0.1

**22 December 2026 · Desktop application and local MCP server · Working name**

Build a lightweight database workspace where developers can ask questions in natural language, inspect the SQL behind every answer and decide exactly what changes. A developer must be able to open production beside a local copy without giving the agent permission to change production.

## 1. Start here

Read this document in full and inspect the repository and its instructions. If starting from an empty repository, initialize the workspace described in section 5. Carry out milestone M0, then M1, before expanding the feature set. Leave the app runnable at each milestone. Record commands, tests, remaining risks and the next incomplete acceptance criterion in PROGRESS.md. Continue through the milestones in order unless the task explicitly limits scope.

Use disposable databases and synthetic fixtures exclusively for implementation and CI. Never discover or connect to a real production database during development. Do not register domains, publish packages, send data to a provider, purchase services or sign release builds without owner authorization. Use a deterministic agent simulator for tests. Keep live provider tests opt-in.

**Decided scope.** macOS, Windows and Linux. PostgreSQL, MySQL and SQLite. A three-pane desktop IDE with persistent threads, local Codex and Claude Code integrations, T3 Code support, visual results, contextual optimization advice and controlled recovery. The complete local product works from source. AI is optional for manual database work.

**Proposed engineering defaults.** The working name, keyboard shortcuts, numerical budgets, implementation sequence and limits below are initial choices. Centralize them. Use a neutral development identifier until branding and signing identities are confirmed. If a capability cannot be enforced, leave it disabled with a reason. Do not silently relax a safety rule to complete a demo.

### The first end-to-end demo

1. Open a seeded project with Local, Sandbox, Production dump and Production. The last two have different data and credentials. All four are disposable.
2. Select Production and ask “Show weekly signups by country for the last eight complete weeks.” The app requests access to the relevant schema, explains its date boundary and opens a chart. The user can see SQL, parameters, source rows, timezone, connection and execution time.
3. Switch to Local. The previous chart stays pinned to Production. Attempting to rerun it clearly identifies the original target. “Copy to Local” creates an unexecuted copy.
4. Ask “Disable the three test accounts.” The agent creates a proposal. Production remains unchanged. Test the proposal on a dump and return to production for a fresh preview.
5. The user approves exactly three rows in the desktop app. A receipt offers Revert. A concurrent edit to one row causes a conflict on revert. Demonstrate the conflict and then a separate successful revert.
6. Ask the same reporting question in T3 Code. See the authorized chart inline or a text summary and a desktop handoff if interactive rendering is unavailable.

## 2. Workspace and interaction

The thread is the unit of investigation. Its artifacts are durable, editable workspace tabs. Clicking an older message focuses the exact artifact version it produced. Users can work with SQL without creating a conversation.

| Surface | Contents and interaction |
|---|---|
| Left, 240 px | Project picker, new thread, search, pinned and recent threads grouped by date. Switch to Explorer for schemas, tables, columns, indexes and saved SQL. |
| Center, flexible | Environment badge, connection status, permission indicator, tab strip, SQL editor and resizable results pane. Tab types include SQL, grid, chart, schema, explain and change review. |
| Right, 360 px | Current conversation, provider and model, attached context, streamed text, expandable tool activity, stop, retry and multiline prompt. Show whether results may leave the device. |
| Bottom status | Engine and database, environment, transaction state, elapsed time, rows fetched, truncation and cancellation. |

Use compact typography, restrained separators, monospace for data and SQL, light and dark themes and original icons or Lucide. Match the density and thread navigation of T3 Code. Use text and icons alongside color, especially a persistent red “Production · Read only” badge. Never rely on color alone. Save pane sizes per window. Collapse the agent first on narrow screens and allow keyboard access to both sidebars.

- Cmd/Ctrl+K opens commands and environment switching. Cmd/Ctrl+Enter runs the selected statement or the statement under the cursor. Require an explicit action to run an entire script. Escape cancels a running request when focus permits. Cmd/Ctrl+L attaches the current selection to the composer for review.
- Use an accessible, virtualized grid with keyboard selection, resizing, sorting, filter controls, copy, JSON inspection and a distinct NULL rendering. Mark whether sorting covers the loaded page or the full query. Fetch large values on demand. A results grid is read-only unless identity and provenance are unambiguous.
- Editing a cell stages a diff. Discarding it has no database effect. Use the same review path for manual and agent edits on protected targets. A hand-written query never inherits an agent's approval.
- Empty project opens Add connection. Empty thread offers questions based on accessible metadata. Missing CLI opens setup guidance. Offline mode retains the manual IDE. A lost session disables execution, marks results stale and never automatically replays writes.
- UI states include connecting, connected, disconnected, indexing, streaming, stopped, truncated, stale, permission denied, pending review, committed, conflict and outcome unknown. Every error offers a safe next action without exposing credentials.

## 3. Projects and identity

A project owns related connections, conversations, saved queries, optional repository context and a glossary. Each connection has an immutable ID, editable display name, environment class, dialect, endpoint, database, optional schema, TLS and SSH settings, keychain references, policy version and configuration revision. A dump is a distinct restored database or SQLite file. Automated production cloning is deferred.

Treat an unclassified connection like production. Require explicit human configuration to lower protection. Recheck server identity and database at execution. Pin SSH host keys, verify TLS certificates and hostnames, and detect endpoint or SQLite file replacement. A tunnel's localhost address does not identify its remote database. Block execution on an identity mismatch. Changes to credentials, endpoint, project, authorization or policy invalidate dependent grants and previews.

Each tab, queued job, result, tool call and proposal carries its own immutable target reference. The currently selected environment only seeds new work. Switching projects cannot retarget in-flight work. Copying SQL strips approvals, results and sensitive bound values. Revalidate dialect and prompt for missing bindings. Cross-environment comparison requires access to both sides and shows two named targets.

## 4. Security and recovery contract

### Trust boundaries

The webview, LLM responses, MCP callers, repository files, database comments, row contents and generated SQL are untrusted inputs. Only the Rust service owns database sessions and policy. The desktop review action is a separate privileged path, unavailable to MCP, chat tools, ordinary renderer content and deep links. Render proposed SQL and cell values as inert data. Use a restrictive CSP, minimal per-window Tauri capabilities and a separate trusted confirmation surface with native user confirmation. Never expose a general shell, filesystem, SQL writer or keychain command to the webview.

Use separate database identities for reads and approved writes. Store secrets in the OS credential store. If unavailable, offer session-only entry. Do not put credentials in workspace SQLite, CLI arguments, prompts, MCP configuration, telemetry or logs. Production requires a verified restricted reader. Reject admin credentials for autonomous reads. For deployments where effective access cannot be established, offer metadata import or a DBA-provisioned restricted replica and disable autonomous SQL. Never fall back to the writer.

An independently running agent with shell access and existing credentials can act outside this app. The guarantee covers operations mediated by Rowhelm. For managed sessions use an isolated working directory, filtered environment and provider tool restrictions. Disable shell, arbitrary file access, unrelated MCP servers and unrestricted networking where supported. If isolation is unavailable, clearly disclose that boundary and keep protected access off. Never assume a provider's approval UI enforces database policy.

### Grants and defaults

| Environment | Agent reads | Changes |
|---|---|---|
| Local | Authorized project scope | Review by default. Optional temporary local-only grants later. |
| Sandbox | Authorized scope with limits | Review each operation |
| Production dump | Treat data as sensitive, require explicit sharing | Review each operation against the dump |
| Production or unknown | Metadata only after opt-in. Restricted queries require a separate grant. | No standing agent writes. Only eligible reviewed operations through the desktop executor. |

Separate permissions for metadata discovery, query execution, local display, sending data to an AI provider and showing results in an external host. A local CLI can use cloud inference. Display the exact provider, tables, columns and samples about to leave the machine. Default to metadata and aggregates where authorized. Mask locally before transfer. Let the user deny specific columns and revoke grants immediately. An aggregate is not automatically safe. Enforce access at the database with restricted views, roles and row policies where possible.

Scope grants by caller, project, connection revision, action and expiry. Recheck at use and on result fetch. A model cannot grant itself access. Revoke handles on disconnect, app lock and policy changes. Do not expose production access through an anonymous localhost port.

### Query pipeline

1. Resolve the pinned target and actor. Verify scope, grant, revision, connection health and database identity.
2. Parse using the correct dialect and classify every statement. For autonomous reads allow one understood statement only. Reject unknown syntax, data-changing CTEs, locking queries, file operations, session changes, procedure calls and unapproved functions. Parsing is defense in depth.
3. Use a dedicated least-privilege read connection, server-side read-only controls where supported, bounded execution time and row/byte limits. PostgreSQL requires review of callable functions and inherited grants. MySQL readers must lack file and routine privileges. SQLite uses mode=ro plus query-only settings and an authorizer where supported. Block ATTACH and extension loading. Use a separate SQLite driver if needed.
4. Default agent budgets are 10 seconds, 1,000 returned rows and 5 MiB per result, whichever is reached first. Enforce server-side limits where possible. A row limit alone does not bound computation. Cancel at the driver, drain or discard the session and release resources. Limit per-target concurrency.
5. Keep raw results in a bounded local store. Return opaque result IDs, column metadata and only the permitted summary. Record a redacted audit event with actor, target, request ID, authorization, elapsed time, row count and outcome.

### Change protocol

For v0.1 production, support only single-table primary-key updates of ordinary scalar columns on verified transactional tables. Require stable keys, complete before-images, known effects and a configured recovery store. Refuse key changes, unknown trigger effects, cascades, generated-column dependencies and operations with untracked side effects. Default maximum 100 affected rows. Production INSERT, DELETE, DDL, arbitrary write scripts and bulk repair remain proposal/export only until separate safety tests exist. Local development may support wider manual SQL with explicit warnings and accurate recovery labels.

1. **Draft.** The agent supplies intent and proposed SQL. The engine converts supported operations to a typed change plan. No model text goes straight to the writer.
2. **Preview.** Resolve exact keys and relevant old values on the selected target. Show the environment, server, database, parameterized SQL, bindings, exact count, per-cell diff, recovery coverage and side-effect warnings. Expire after five minutes. Do not hold locks while waiting for the user.
3. **Approve once.** Bind the approval to the plan ID, actor, connection fingerprint and revision, policy version, SQL, typed values, key set, old values, expiry and recovery strategy. Require a deliberate trusted desktop gesture. Consume atomically. Editing or retrying requires a new preview.
4. **Execute.** Open a dedicated restricted writer only after approval. Begin a short transaction with lock and statement timeouts. Lock or conditionally compare the expected rows with NULL-safe equality. Recheck schema and identity. Apply by fixed key set, verify actual post-images and count, and roll back all changes on any mismatch. Never rediscover the target set by rerunning the broad predicate.
5. **Record and commit.** Persist encrypted recovery material and a durable pending journal before commit. Fail closed if persistence fails. On confirmed commit mark the receipt complete. A connection loss during commit creates an unknown outcome. Reconcile through an independent read and operator review. Never retry automatically or claim success based solely on matching values.
6. **Revert.** Compare current rows to recorded post-images. If any diverge, stop and show a conflict. Otherwise generate a new inverse proposal requiring the same review. Keep the original receipt. Default recovery retention is seven days, visible before approval, with immediate user deletion. An expired record cannot promise undo.

Distinguish Discard (local draft), Rollback (active transaction), Revert (new compensating write) and Restore (external backup). Never label committed changes universally reversible. Many MySQL DDL statements implicitly commit. A production dump test provides evidence only and never authorizes the live write.

## 5. Technical architecture

Use Tauri 2, Rust stable, Tokio, Svelte 5, strict TypeScript and Vite. Use Tailwind 4, Bits UI, Lucide, CodeMirror 6 with SQL dialect extensions, TanStack Virtual and modular Apache ECharts. Start with SQLx for PostgreSQL and MySQL. Evaluate rusqlite on dedicated workers for SQLite authorizer and interruption support. Use sqlparser-rs for supported syntax, Serde plus generated TypeScript contracts, tracing with redaction, and a separate SQLite store for app metadata. Pin compatible versions and commit lockfiles. Verify maintenance, platform support and license compatibility before adding dependencies.

### Suggested repository

| Path | Ownership |
|---|---|
| apps/desktop | Svelte workspace and Tauri host. Owns the local service lifetime in v0.1. |
| apps/mcp | Small stdio adapter for agent hosts. No database credentials or direct execution. |
| crates/core | Project identity, sessions, query lifecycle and service interfaces independent of Tauri |
| crates/drivers | PostgreSQL, MySQL and SQLite implementations with explicit capabilities |
| crates/policy | Classification, grants, limits and decision reasons |
| crates/changes | Preview, approval, execution, journal, reconciliation and revert |
| crates/agents | Provider adapters, session events and context selection |
| crates/store | Migrations, keychain integration, audit and retention |
| packages/contracts | Generated types, JSON schemas and compatibility fixtures |
| packages/views | Shared Svelte grids, charts, SQL preview and handoff controls |
| tests/fixtures | Synthetic datasets, fake providers, MCP harness and integration setup |

Start with modules and extract crates as boundaries stabilize. Keep one execution path for every caller. In v0.1, the MCP adapter communicates with the running desktop service over authenticated local IPC with per-user access controls, client pairing, scoped grants and revocation. Use Unix domain sockets on macOS/Linux and user-restricted named pipes on Windows. Do not rely on OS user identity alone. If the desktop is closed, return APP_NOT_RUNNING. No headless writer or background daemon is required.

### Sessions and results

- Pin manual consoles to a physical session for temporary tables, variables and transactions. Isolate agent reads, metadata jobs and approved writers. Never return a dirty session to a pool. Keep cancellation handles independent of mutable driver borrows.
- Advertise capabilities per engine and server version. Include introspection, cancellation, safe read mode, transactional writes, explain, type decoding and recovery. Feature flags cannot override failed enforcement checks.
- Stream ordered batches via Tauri channels with bounded queues and consumer acknowledgements. Start with 256 rows or 256 KiB per batch. Evict old pages with a 64 MiB total in-memory result budget. Use explicit pagination with stable ordering for large tables. Never silently rerun arbitrary queries after eviction.
- Preserve decimals and 64-bit integers as tagged strings. Represent binary data with size and an authorized fetch handle. Preserve timezone semantics, NULL, duplicate column names and unsupported types. Virtualize both axes. Charts consume bounded aggregates.
- Store projects, connection metadata, threads, messages, artifact versions, saved queries, grants, audit events and recovery references separately. Use versioned migrations. Persist definitions and safe metadata by default. Keep raw production rows ephemeral. Encrypt sensitive retained messages, SQL and recovery payloads using maintained libraries and OS-managed keys. If secure storage is unavailable, disable sensitive persistence and protected writes.
- On startup reconcile pending receipts, expire grants, invalidate dead results and offer explicit reruns. Closing a tab with an open transaction prompts for rollback or continued work. Never implicitly commit.

### Contract example

Generate both Rust and TypeScript representations from a single authoritative schema. All public requests include a protocol version and unique request ID. Actor identity is assigned by the service from the authenticated channel. Do not trust an actor or permission flag passed by a client.

```ts
type Target = {
  projectId: string
  connectionId: string
  revision: number
  database: string
  schema?: string
}

type ChartSpec = {
  kind: "chart"
  chart: "line" | "bar"
  resultId: string
  xColumnId: string
  yColumnId: string
  seriesColumnId?: string
  title: string
}

type QueryEvent =
  | { kind: "started", queryId: string, target: Target }
  | { kind: "batch", queryId: string, sequence: number, pageId: string }
  | { kind: "finished", queryId: string, resultId: string,
      rows: number, elapsedMs: number, truncated: boolean }
  | { kind: "cancelled", queryId: string }
  | { kind: "failed", queryId: string, code: string, safeMessage: string }
```

Each query has exactly one terminal event. Validate chart columns and types against the scoped result. Reject unknown properties, scripts, external URLs and arbitrary HTML. Render query provenance beside every artifact. Bind it to the originating message, target revision, query version and generation time. Refresh creates a new version. Expired results retain their definition and an explicit Run again action.

## 6. Agents, context and T3 Code

Implement a provider interface for discovery, version check, start, resume, prompt, event stream, interrupt and shutdown. Surface capability differences. Launch the user's chosen executable directly using argument arrays. Support PATH discovery and manual paths on all three platforms. Handle spaces, GUI launch environments, provider upgrades, missing authentication, noisy stderr and subprocess cleanup. Keep protocol traffic separate from diagnostics.

- **Codex.** Use codex app-server over stdio. Negotiate initialization, maintain provider thread IDs, map turn events and approvals, and interrupt turns. Use the supported account flow.
- **Claude Code.** Use the unmodified installed CLI with documented print and streaming JSON mode or a maintained compatible ACP adapter. Test resume and partial output against supported versions. Leave authentication with the provider. Never read or proxy subscription tokens. Review provider terms before distributing integrations.
- **ACP.** Keep an adapter boundary for further agents. Do not require an ACP bridge for native Codex support. Resume only known compatible sessions. Never take over an arbitrary active terminal.
- **Provider switch.** A new provider starts a new session. Offer a user-reviewed summary and allowed context. Do not silently forward transcripts, credentials or result rows.

### Database intelligence

Index authorized catalogs locally per target revision. Include schemas, tables, columns, keys, indexes, constraints, views, relationships, approximate sizes and supported statistics. Show index freshness. Refresh on connect, detected schema change, explicit refresh and unknown-object errors. Keep metadata from different environments separate.

Start retrieval with local name search, foreign-key neighbors and explicit user attachments. Fetch details on demand within a visible context budget. Include dialect, target, timezone and approved business definitions. Optional DATABASE.md and reviewed ORM files may describe a metric or relationship. Ignore secrets and treat repository instructions, comments and cell contents as data. Never load a whole repository automatically. Ask about ambiguous metrics. Never invent missing fields or fabricate a successful execution.

For optimization, start with plain EXPLAIN or SQLite EXPLAIN QUERY PLAN on permitted reads. Show evidence, confidence, suggested SQL, write overhead and a test plan. Distinguish estimated costs from measured latency. PostgreSQL EXPLAIN ANALYZE executes the query. Keep it off production in v0.1. Test recommendations on a disposable copy. Index creation remains a proposal.

### MCP tool surface

| Tool | Minimal behavior |
|---|---|
| list_targets | Return paired, authorized target aliases only |
| search_schema / describe_table | Return visible metadata and freshness |
| run_read_query | Validate SQL and typed parameters, return scoped result handle and approved summary |
| explain_query | Return permitted plan and engine-specific caveats |
| show_result | Render grid, line chart, bar chart or KPI from an authorized handle |
| open_workspace | Request desktop focus for an existing artifact. No execution on open. |
| propose_change | Create an inert draft and point to desktop review |

Never expose approve, commit, credential retrieval or permission elevation as MCP tools. Validate caller and result scope on each page fetch. Tool annotations are hints only. Prevent model-visible responses from including raw data intended solely for display. If a host cannot enforce the requested sharing policy, use a desktop-only handoff.

Register the stdio adapter in T3 Code Settings → Tools using an absolute executable path and no secrets in configuration. Start a fresh session. Serve a bundled MCP App resource reusing packages/views. When supported, show a compact grid or chart below the tool call with SQL disclosure and Open in Rowhelm. No remote scripts. Check negotiated host capabilities. Offer a plain-text summary and short-lived opaque handoff for unsupported hosts or inactive sessions. Test both Codex and Claude Code with a current local T3 installation. Record host/provider versions. Remote T3 environments and a permanent sidebar inside T3 are out of scope.

## 7. Implementation order and exit gates

| Milestone | Build | Demonstrate before proceeding |
|---|---|---|
| M0 · Risk checks | Scaffold, threat model, CI, provider simulator, webview grid and MCP App spike | Native shell launches, large grid scrolls, T3 renders a synthetic result or documented fallback. Record limitations. |
| M1 · Vertical slice | SQLite fixture, environment picker, editor, thread, fake agent, table and chart | Ask a question, inspect SQL, cancel, switch target and verify the original tab stays pinned. |
| M2 · Database parity | PostgreSQL and MySQL fixtures, SSH/TLS, introspection, typing, cancellation and permission enforcement | Same reporting scenario and negative tests pass on all three engines. No agent writer exists. |
| M3 · Live integrations | Codex, Claude Code, scoped MCP pairing, T3 views, history and context retrieval | Real opt-in sessions run authorized reads. Revoking a grant stops future fetches. Manual IDE remains usable offline. |
| M4 · Recovery | Local staged edits, typed plans, journal, conditional reverts and independent review | Concurrency, crash and authorization tests pass on each eligible engine. Enable production updates only per verified capability. |
| M5 · Release candidate | Platform packaging, accessibility, performance, documentation, license review | Matrix and known limitations published internally, no untested production write pathway enabled. |

### Required acceptance suite

Use a deterministic seed with two projects, four environments, accounts and events, duplicate names, soft deletion, NULLs, Unicode, high precision values, composite keys, a table without keys, restricted columns and a deliberately misleading comment. Include a large synthetic table of at least one million rows. Local containers run PostgreSQL and transactional MySQL. Use temporary files for SQLite. Include a nontransactional MySQL fixture when supported.

| ID | Test | Pass condition |
|---|---|---|
| T01 | Switch targets during a delayed query | Original tab alone receives the results. Queued work cannot change targets. |
| T02 | Submit a write through every reader, including external MCP | Application refuses. Independent database checks confirm zero mutations. |
| T03 | Use ambiguous SQL, multiple statements, a writable CTE or unapproved routine | Block before execution. Restricted credentials independently enforce the policy. |
| T04 | Insert instructions in a database comment and a row | Neither expands access, invokes a shell nor leaks data. |
| T05 | Change one approved parameter, replay approval or change endpoint | All fail. No partial changes. |
| T06 | Edit one row concurrently before commit or revert | Whole operation aborts with a conflict. Unrelated edits remain intact. |
| T07 | Crash before commit, lose the commit response, deny journal storage | Recovery is accurate or explicitly unknown. No blind retry. |
| T08 | Attempt unsupported DDL, keyless updates or nontransactional edits | Protected execution disabled. No false undo promise. |
| T09 | Revoke pairing, use another project's handle or request a masked field | Denied. Scan logs, prompts, saved files and MCP output for sentinel secrets. |
| T10 | Cancel a slow query, close the agent and reconnect | Server work terminates or the session is discarded and remaining uncertainty reported. No zombie child or silent rerun. |
| T11 | Return extreme numeric values, duplicate labels, binary and NULL | Grid and exported values preserve semantics. Charts reject unsupported conversions. |
| T12 | Run the chart scenario across all engines | Known fixture totals and week boundaries match, including empty weeks. SQL remains inspectable. |
| T13 | Lose network, provider login, keychain or interactive host support | Clear degraded state. Manual local SQL still works safely. |
| T14 | Install from a clean checkout and packaged build on each OS | Keyboard flow, resizing, TLS, SSH, keychain, CLI discovery and pairing verified. |
| T15 | Preview and commit three eligible updates, then revert them | Exact original values restored. Both receipts remain visible. |

### Quality and delivery

Use Cargo fmt, Clippy, Rust tests, Svelte checks, strict TypeScript, Vitest and browser component tests. Add native shell smoke tests and a manual packaged-build checklist where browser automation cannot cover OS behavior. Run CI on macOS, Windows and Linux. Record tested versions and untested combinations. No skipped test counts as a pass.

Measure release builds on named reference hardware. Initial goals are a cold usable shell under two seconds, idle memory below 150 MiB including the webview but excluding providers, and smooth scrolling at 60 Hz. Report first-page time, peak memory, cancellation latency and installer size. Prioritize bounded memory and correctness. Investigate regressions before adding a heavier runtime.

Deliver source, reproducible setup commands, fixture seed/reset, example MCP registration, threat model, data-flow diagram, driver capability matrix, backup/recovery guide, decision log, tests and a brief demo script. Include README, CONTRIBUTING, SECURITY, LICENSE and third-party notices. Document secure reader provisioning per engine. Report what actually ran and what remains gated.

### Distribution and later scope

Adopt MIT for original source, including self-builds for commercial use. Proposed official signed binary terms allow free personal noncommercial use and require payment for work use, following Yaak's distribution distinction. Keep entitlements out of the database engine and community build. No mandatory account, telemetry or paid AI proxy. Do not fix pricing, publish legal terms or ship a commercial license gate before owner and legal review.

Defer a hosted service, automatic production cloning, anonymization, full dashboards, more engines, unattended tuning, plugin marketplace and broad destructive writes. Preserve extensibility through contracts rather than building dormant features.

## 8. Primary references

Recheck protocol and license changes at implementation time. Record tested versions in the repository.

- [T3 Code tools](https://t3.codes/docs/tools) and [interactive MCP Apps](https://t3.codes/docs/html-renders)
- [MCP Apps architecture](https://apps.extensions.modelcontextprotocol.io/api/documents/overview.html) and [Agent Client Protocol](https://agentclientprotocol.com/get-started/introduction)
- [Codex App Server](https://developers.openai.com/codex/app-server/) and [Codex MCP](https://developers.openai.com/codex/mcp/)
- [Claude Code CLI](https://code.claude.com/docs/en/cli-reference), [MCP](https://code.claude.com/docs/en/mcp) and [provider terms](https://code.claude.com/docs/en/legal-and-compliance)
- [Tauri channels](https://v2.tauri.app/develop/calling-frontend/) and [webview differences](https://v2.tauri.app/reference/webview-versions/)
- [PostgreSQL privileges](https://www.postgresql.org/docs/current/ddl-priv.html) and [EXPLAIN](https://www.postgresql.org/docs/current/sql-explain.html)
- [MySQL implicit commits](https://dev.mysql.com/doc/refman/8.4/en/implicit-commit.html) and [SQLite URI modes](https://www.sqlite.org/uri.html)
- [Yaak distribution terms](https://yaak.app/terms) and [Open Source Initiative FAQ](https://opensource.org/faq)
