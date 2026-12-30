# Changelog

What changed for the people who use Mirno, newest version first. The reasons are in [decisions](docs/decisions.md).

Versions follow [Semantic Versioning](https://semver.org). Before 1.0, a new minor version can change how something works.

## 0.3.0 · 2026-12-30

Mirno works with many databases of one PostgreSQL server.

This official build is free for everyone, at work too, like the ones before it.

- **Several databases of one PostgreSQL server.** Leave **Database** empty when you add a connection, and Mirno lists the databases that your login can open. Tick the ones you want. They are listed under the name of the server, and each keeps its own history and its own access for agents. **Edit connection** adds more of them later, and passes a new address or password on to the others that used the same one.
- **Dumps that are made again.** Tick **New copies replace this database** for a PostgreSQL dump that is dropped and created again under the same name. Mirno then goes on with the new copy, marks results from the one before, and ends the access you gave when an agent asked. It keeps no session open there, so the job that makes the copy is not held up.
- **One picker for databases.** Click the name at the top of the project pane or under the message field. Your choice counts for the Explorer, for new tabs and for your next question. Before, the Explorer had a menu of its own. With many databases the list has a search and scrolls. **Add databases from this server…** leads to the ones you have not added yet.
- **Going on with a new database.** After you add one, **Open** makes it the current database in the main window. Before, you had to look for it there.
- **Choosing databases in the setup.** Type a part of a name and press Enter to tick it. The list says which ones are chosen, and it comes into view after **Test connection**.
- **Empty databases.** The Explorer says when a database has no tables that your login can see.
- **New and missing databases.** The picker says how many databases appeared on a PostgreSQL server and which one is not there any more. The list in **Edit connection** marks the new ones.
- **Servers without encryption.** You can choose to connect unencrypted to a server on another computer. Others on the network can then read and change what is sent, so use it only on a network you trust. The password itself is never sent that way, so many MySQL 8 accounts cannot sign in without encryption. Wherever Mirno asks you to approve something there, the server is named "Unencrypted:". A version before this one cannot open such a connection.
- **The command palette.** It always starts at the first command. Before, Enter right after opening it could run the one you used last.
- **Why a connection failed.** When a server offers no encryption, Mirno says so and names the ways to go on.
- **Cancelling on MySQL.** A cancel no longer waits for minutes when the server has gone silent.
- **Login methods of MariaDB.** A server that asks for one gets a readable refusal. Mirno could stop working on that connection before.
- **`localhost` behind an SSH tunnel.** It now always means the SSH host itself, whatever that host takes the name for. Mirno asks for the address `127.0.0.1` or `::1`, so a host that allows a tunnel only to the name `localhost` refuses it. Allow the address there too.

## 0.2.0 · 2026-12-28

Mirno runs on Windows.

This official build is free for everyone, at work too, like the one before it.

- **Windows.** A setup program for 64-bit Windows 10 or later, on Intel and AMD processors. Agents and paired programs work there too. It was tested on Windows Server 2025 and tried on one Windows computer.
- **The warning of Windows.** The setup program is not signed. Windows says that it does not know who made it. Choose **More info**, then **Run anyway**. Where an administrator does not allow that, it cannot be installed.
- **Agents on Windows.** Claude Code and Codex are found when they come from the installers of their makers. One that was installed with npm is not found.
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
