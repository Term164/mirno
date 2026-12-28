# Programs you pair with Mirno

An editor or another agent can use Mirno's tools without Mirno starting it. A person pairs it once. This page is about those programs. For agents that Mirno starts itself, see [agents](agents.md).

## Pair one

1. In Mirno, open Settings, then Programs. Name the program and pick a project.
2. Confirm in the system dialog.
3. Copy the command or the JSON entry into the program's MCP settings. In T3 Code that is Settings, then Tools.

The entry starts `mirno-mcp --pairing <key file>`. It names a file and holds no secret. The program can be started before Mirno, and finds it again after Mirno was closed.

## What it can do

| Without asking                                                                    | After a person allowed it                                         | Never                                            |
| --------------------------------------------------------------------------------- | ----------------------------------------------------------------- | ------------------------------------------------ |
| See the names, environments and database types of the connections of one project. | Read definitions, run a read, fetch the rows of a result it made. | Approve or commit a change, or widen its access. |
| Draft a change for the person to review.                                          |                                                                   | See that another project exists.                 |

A program asks even for a local database, because what it reads leaves Mirno. That holds too where agents in Mirno read without asking. A connection that a person closed to agents is not in the list of a program, and a call that names it is refused. The question is shown over the work in Mirno's window, and the answer is confirmed in the system dialog.

Each connection is a caller of its own. It starts without access, also when the same program connects again. Its access, queries and open questions end when it leaves, when the pairing is removed and when Mirno closes. Revoking a grant in Settings stops the next fetch.

A host may give up on a call before a person has answered. The question stays, and the answer counts for the next try. One question is open at a time for each connection.

A no counts for the whole program for a few minutes. The same question, or a wider one, is then refused without asking again, also from a new connection. After several noes in that time the program can ask nothing until the oldest is over. A yes starts the count again.

A program cannot crowd out the person: one place for queries is kept free on each connection, its rows can fill only a part of the result memory, only so many of its drafts can wait, and it can bring the window forward only a few times a minute.

Before the answer, the question makes no connection to the database. Columns to hide are read when the person asks for them.

## The key

- The key file is in `link/clients` in Mirno's data folder. Only the user can read it. Mirno's own database keeps a digest, which opens nothing.
- The key opens the private socket while Mirno runs. By itself it reads no data.
- Removing the pairing ends its connections first, then deletes the file and the record.
- Any program that runs as the same user can read the file and pass for the paired one. It would still have to ask, under the paired program's name. That is why the dialog and the question say where rows go, and why access ends with the connection.

## Limits

- A table or chart is drawn only in a program that shows views, such as T3 Code. It has not been looked at in T3 Code itself. How it works is in [views](t3-code.md).
- A system dialog stays on screen when its question has ended, for example because the program left. Allowing it then does nothing.
- A program can connect and leave as often as it likes. Each time is written to the audit log.
- Mirno cannot see what a program does with the rows it gets.
- One Mirno at a time serves a data folder. On Windows, a second one that gets no sign from the first within five seconds takes over, and the first one's agents then get no tools. The installed app starts only once, so this concerns builds from source.
- The numbers are in `pairing` and `link` in `config/defaults.json`.

## Tests

`pnpm test:agents` pairs a program with the real service, starts the real `mirno-mcp` and goes through reading, a view, revoking, removing, closing Mirno and a call that is cancelled. The rules are tested in `crates/core/tests/clients.rs` and `crates/link/tests/link.rs`.
