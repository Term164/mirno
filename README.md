<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="brand/mark-dark.svg">
    <img src="brand/mark.svg" width="88" alt="">
  </picture>
</p>

<h1 align="center">Mirno</h1>

<p align="center"><strong>Make production less scary.</strong></p>

<p align="center">
  The open-source desktop database client for developers and their agents.<br>
  PostgreSQL, MySQL and SQLite, with the coding agent you already use.
</p>

<p align="center">
  <a href="#try-it">Try it</a> ·
  <a href="docs/demo.md">Demo</a> ·
  <a href="docs/capabilities.md">What works</a> ·
  <a href="docs/threat-model.md">Threat model</a> ·
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/investigation-dark.png">
    <img src="docs/images/investigation-light.png" alt="Mirno with the conversation on the right, and in the middle the SQL that answered it, a line chart of weekly signups by country and the label Production, Read only">
  </picture>
</p>

You have the right SQL open, two connections that look alike, and your finger above Enter. Mirno is built for that moment. Ask a question in plain English, follow the answer back to the SQL, and see exactly which rows a change would touch before you decide.

> [!NOTE]
> Mirno is in early development, and has only been tested on made-up data. [Download it](https://github.com/Term164/mirno/releases/latest) for a Mac with Apple silicon and macOS 14 or later, or for 64-bit Windows 10 or later. You can also [build it from source](#build-it-from-source).

## What you get

- **You always know where you are.** Every tab keeps the database it was opened on, with its name, colour and symbol. Switching to another environment never moves your work.
- **Answers you can check.** The agent shows its SQL, its dates and its rows, as a table or a chart. You can edit the query and run it yourself.
- **Your way through a large database.** Hundreds of tables open as a map of areas. Click a table to keep what it is connected to, or open a row and walk to the rows that belong to it.
- **Your own agent.** Mirno starts the Claude Code or Codex you have installed and signed in to. It sells no tokens and never reads your sign-in. No agent? The client works without one.
- **Agents ask first.** Before an agent reads, you see which tables it wants and whether rows go to a remote model. You can hide columns, and take the access back. On a local database you decide how often it asks.
- **Changes you review.** An agent can only draft a change. You see each row with its old and new value, and a system dialog has the last word.
- **A way back.** A saved change can be reverted for seven days, as long as nobody has touched those rows since.
- **Made to look at all day.** Light and dark, the four flavours of Catppuccin, or [a theme of your own](docs/themes.md). SQL is in JetBrains Mono, or in [the font you like](docs/themes.md#the-code-font). Production stands out in every one of them.
- **Local and quiet.** No account, no telemetry. Mirno looks for a newer version only when you ask it to. Conversations and SQL are encrypted on your computer, and passwords stay in its credential store.

## 276 tables. One picture.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/map-dark.png">
    <img src="docs/images/map-light.png" alt="A map of a made-up shop with 276 tables in 16 areas, such as orders, products and users, and lines between the areas that are connected">
  </picture>
</p>

Mirno puts tables that belong together into areas, from their foreign keys and names. You can name the areas yourself, or let your agent suggest names. The Explorer uses the same ones.

## Three rows. One decision.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/review-dark.png">
    <img src="docs/images/review-light.png" width="640" alt="The review window, asking whether to update 3 rows in accounts on Production, with the current and the proposed value of each row">
  </picture>
</p>

1. You ask the agent to disable three test accounts. It drafts an `UPDATE`, and nothing has changed.
2. You try the draft on a dump of production first, if you have one.
3. You review the exact rows and approve once. Mirno writes those rows and no others. If one of them changed in the meantime, it writes nothing.
4. You get a receipt, with **Revert** on it.

[How a change is made and undone](docs/changes.md).

## What it works with

|                 | Today                                                                                                          |
| --------------- | -------------------------------------------------------------------------------------------------------------- |
| Read            | SQLite, PostgreSQL 14 or later, MySQL 8.0.16 or later. Tested on PostgreSQL 18 and MySQL 8.4                   |
| Change and undo | SQLite, PostgreSQL 18, MySQL 8.4                                                                               |
| Connect         | TLS with a checked certificate, or an SSH tunnel                                                               |
| Agents          | Claude Code. Codex is built in, but has not answered a real question in Mirno yet                              |
| Other programs  | Any that speak MCP and that you [pair](docs/programs.md). Results can appear [inside T3 Code](docs/t3-code.md) |
| Platforms       | macOS and Windows. Linux is planned                                                                            |

Rows can be added and deleted on local databases only. Not there yet: changing table definitions. [What works, and what does not](docs/capabilities.md) has the full list, with every version that was tested.

## Try it

Mirno has its [downloads](https://github.com/Term164/mirno/releases/latest) on GitHub:

- **Mac:** open the disk image and drag Mirno into your Applications folder.
- **Windows:** run the setup program. It is not signed, so Windows warns that it does not know who made it. Choose **More info**, then **Run anyway**.

It works without an account. On the first start you can open a sample shop with made-up data, or connect a database of your own.

When you connect a real database, your own login is enough to start. Outside Production, Mirno uses it once to create an account that can only read. For Production it writes the [script](docs/accounts.md) for your administrator.

## Build it from source

You need [`rustup`](https://rustup.rs), Node 22 or later and pnpm 11. Mirno opens with made-up data, so you can look around before you connect anything.

```bash
git clone https://github.com/Term164/mirno.git
```

```bash
cd mirno && pnpm install
```

```bash
pnpm dev:desktop
```

To use a browser instead of the native window, run `pnpm dev:web`. The [demo](docs/demo.md) leads through everything in about ten minutes.

## How it stays careful

- Agents read through a connection that cannot write, one statement at a time, with limits on time, rows and size.
- No tool lets an agent approve a change or widen its own access.
- Reading a table and sending its rows to a model are two separate permissions.
- When Mirno cannot enforce a rule on a database, the feature is off there and it says why.

This covers what goes through Mirno. An agent with its own shell and its own password for your database can go around it. The [threat model](docs/threat-model.md) says what is enforced, what is only partly covered, and what is not covered at all. Found a hole? [Report it privately](SECURITY.md).

## Documents

| To                                 | Read                                                                                                                                                                                                                   |
| ---------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Use it                             | [What works](docs/capabilities.md), [accounts](docs/accounts.md), [changing data](docs/changes.md), [backup and recovery](docs/backup.md), [themes](docs/themes.md)                                                    |
| Ask with agents and other programs | [Agents](docs/agents.md), [paired programs](docs/programs.md), [views in T3 Code](docs/t3-code.md)                                                                                                                     |
| Judge its safety                   | [Threat model](docs/threat-model.md), [PostgreSQL and MySQL](docs/server-engines.md), [security](SECURITY.md)                                                                                                          |
| Work on it                         | [Contributing](CONTRIBUTING.md), [progress](PROGRESS.md), [changelog](CHANGELOG.md), [releasing](docs/releasing.md), [decisions](docs/decisions.md), [sample data](docs/fixtures.md), [the brief](docs/spec/README.md) |

## Contributing

Bug reports and pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) explains where to start, how to set up and what has to pass, and there is a [code of conduct](CODE_OF_CONDUCT.md). Please use made-up data in reports, never rows from a real database.

Mirno is written in Rust and Svelte, on [Tauri](https://tauri.app).

## The name

Mirno means "calmly" in Slovenian. Say MEER-no. It is named after the feeling we wanted when opening a production database.

## Licence

The source code is under the [MIT licence](LICENSE). You may build and use it for any purpose, including commercial work. The official builds so far are free for everyone, at work too. Later ones may need a paid licence for work. The source code stays under the MIT licence for every version released. What others wrote is named in [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt).

The plan is to make later official builds free for personal use and paid for commercial use, with every feature in both. Those terms are not final and nothing is on sale.
