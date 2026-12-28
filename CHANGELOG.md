# Changelog

What changed for the people who use Mirno, newest version first. The reasons are in [decisions](docs/decisions.md).

Versions follow [Semantic Versioning](https://semver.org). Before 1.0, a new minor version can change how something works.

## Not released yet

- **Accounts.** When everybody can change data in a PostgreSQL database, Mirno says so and names the tables. Before, it blamed the account it had just created.

## 0.1.0 · 2026-12-27

The first version, for Macs with Apple silicon and macOS 14 or later. It has been tried on macOS 27.3 only.

The official build of 0.1.0 is free for everyone, at work too. Later official builds may need a paid licence for work. The source code stays under the MIT licence for every version released.

- **Databases.** PostgreSQL, MySQL and SQLite, with TLS or an SSH tunnel.
- **Agents.** Questions to the Claude Code you have installed. They ask before they read, and can only draft a change. Codex is built in and has not answered a real question yet.
- **Changes.** A review of the exact rows, a system dialog that approves once, a receipt, and a way back for seven days. A change can be tried on a dump first.
- **Finding your way.** A map of the tables, by areas in a large database, and a row that opens with the rows it is connected to.
- **Results.** Tables, nine kinds of chart, plans, and export as CSV or JSON.
- **Rows.** Editing cells everywhere a change is possible, adding and deleting on local databases.
- **Look.** Light and dark, Catppuccin, themes of your own, and a choice of code fonts.

[What works, and what does not](docs/capabilities.md) has the details and the known limits.
