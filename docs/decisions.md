# Decision log

| Date | Decision | Why |
|---|---|---|
| 2026-12-22 | Rust types in `crates/contracts` are the authoritative schema. ts-rs writes TypeScript, schemars writes JSON Schema. | One source for both languages; unknown fields are rejected at the boundary. |
| 2026-12-22 | One `Request`/`Response` pair for the renderer, a separate `ToolCall` for agents. Approval exists in neither. | The brief requires approval to be unreachable from chat, MCP and ordinary renderer content. |
| 2026-12-22 | `rusqlite` for SQLite, on dedicated threads. | It exposes the authorizer, progress and interrupt hooks that a safe reader needs. |
| 2026-12-22 | A development bridge serves the real service to a normal browser, restricted to synthetic fixtures. It is not part of the desktop build. | Browser automation can then test the same Rust path the app uses. |
| 2026-12-22 | No ESLint. | typescript-eslint does not support TypeScript 7 yet. `svelte-check` and strict TypeScript cover the types. |
| 2026-12-22 | Development identifier `local.mirno.desktop`. | Signing identity and domain are not confirmed. |
| 2026-12-22 | Source under MIT. Official signed binaries: free for personal use, paid for commercial use, with a perpetual fallback licence. Around €49 per commercial developer per year is a working figure only. No feature gates, accounts or AI credits. | Owner's choice, following Yaak. No licence check ships before owner and legal review. |
