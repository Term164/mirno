# Working on Mirno

Read `docs/spec/README.md` first. The brief governs safety; the design language governs presentation. Decisions made since are in `docs/decisions.md`. Status is in `PROGRESS.md`.

## Rules that are easy to break

- Contracts live in `crates/contracts`. Never edit `packages/contracts/src/generated` or `packages/contracts/schemas`; run `pnpm contracts:generate`.
- Limits, names, shortcuts and layout numbers live in `config/defaults.json`. Do not repeat them in code.
- Every caller uses `mirno-core`. No second path to a database session.
- The renderer and the tool surface cannot approve, commit, grant or read a credential. A contract test enforces this.
- If a control cannot be enforced, disable the capability and give a readable reason. Never relax a rule to make a demo work.
- Errors shown to people contain no credentials, endpoints with user names, or row values.
- Only synthetic fixtures and disposable databases. Never connect to anything else during development.
- No placeholders or TODO comments. Leave a capability disabled with a reason instead.
- User-facing text follows `docs/spec/design-language.md` section 05: short sentences, real nouns, no promises such as "100% safe".

## Commands

- `pnpm install`, then `pnpm dev:web` for the app in a browser against synthetic data, or `pnpm dev:desktop` for the native shell.
- `pnpm verify` runs every check that has to pass before a merge. `CONTRIBUTING.md` says what each one covers. `pnpm verify web`, `rust` or `tools` runs a part.
- `pnpm verify servers` after a change to a driver or to the SQL check. It needs Docker.
- `pnpm test:agents` after a change to agents, their tools or access, and `pnpm test:agents:codex` after a change to Codex. `pnpm test:agents:views` after a change to views or paired programs. None of them uses an account. `pnpm test:agents:live` uses the real Claude Code and the person's usage, so ask first.
- `pnpm test:parity` after a change to how the service answers. It compares the real service with the in-memory one in `apps/desktop/src/lib/testing`.
