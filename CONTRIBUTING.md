# Contributing

Thank you for looking at Mirno. Start with [`docs/spec/README.md`](docs/spec/README.md) for what it should do and [`PROGRESS.md`](PROGRESS.md) for what works today.

## Set up

You need Rust 1.95 (installed by `rustup` from `rust-toolchain.toml`), Node 22 or later and pnpm 11. Linux also needs the [Tauri system packages](https://v2.tauri.app/start/prerequisites/).

```bash
pnpm install
```

```bash
pnpm dev:web
```

`pnpm dev:web` runs the real service against synthetic databases in a normal browser. `pnpm dev:desktop` opens the native window.

## Before you open a pull request

```bash
pnpm format:check
```

```bash
pnpm check && pnpm test && pnpm lint:rust && pnpm test:rust
```

- Use synthetic fixtures and disposable databases only.
- Change contracts in `crates/contracts`, then run `pnpm contracts:generate`.
- If you change how the service answers, run `pnpm test:parity`. It compares the real service with the one in memory that the component tests use.
- A change to reading, permissions or recovery needs a test that shows the refusal, not only the success.
- If a rule cannot be enforced, leave the capability disabled and say why.

Contributions are made under the [MIT licence](LICENSE).
