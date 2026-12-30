# Decision log

What was decided and why, by subject. A new decision goes at the end of its subject. One that no longer holds is changed or removed; its history is in git.

## Product and process

- Source under MIT. Official signed binaries: free for personal use, paid for commercial use, with a perpetual fallback licence. No feature gates, accounts or AI credits.
  Why: Owner's choice, following Yaak. No licence check ships before owner and legal review. (2026-12-22)
- The official builds up to 0.3.0 are under the MIT licence, for work as well. The providers' terms were not reviewed before them.
  Why: The owner wants people to download Mirno and not build it, and decided so knowing both. Later versions can have other terms, these keep their own. The README and the changelog say so from the start, because a price that comes as a surprise costs trust. (2026-12-27)
- The setup program for Windows is released without a certificate, and the site, the README and the release say so before anyone downloads it.
  Why: Owner's choice for now. A new certificate would not end the warning of Windows until many people have installed Mirno. The one that is cheap for open source is withdrawn once software is sold, which is planned. (2026-12-28)
- What ships from others is under a licence listed in `config/licenses.json`. A check asks Cargo and Vite what ships and writes the notices from it. See [`docs/licenses.md`](licenses.md).
  Why: An update can bring a new licence in unnoticed, and a list written by hand is wrong after the next one. A script of our own reads Rust and JavaScript together and needs no other tool. (2026-12-24)
- The app names only the licence of the source code. It says nothing about official builds.
  Why: Their terms are not final. The About page already stated one of them. (2026-12-24)
- Development identifier `local.mirno.desktop`.
  Why: Signing identity and domain are not confirmed. (2026-12-22)
- An installed Mirno is `dev.mirno.desktop`, with a data folder and credentials of its own.
  Why: The domain is the owner's now. macOS asks for a password before one program reads what another one wrote to the Keychain, and a build for development is another program after every change. (2026-12-27)
- A release build has no sample projects and no simulated agent.
  Why: They are for development. Someone who installs Mirno gets the sample shop, when they ask for it. (2026-12-27)
- The download is made and checked by one script, `scripts/build-release.mjs`. macOS 14 is the oldest version it opens on.
  Why: A build can succeed and still be refused on another computer, or name folders of the person who built it. Older versions of macOS were never tried, and 14 has not been either. (2026-12-27)
- There is no `changes` crate. Previewing, approving and undoing a change is the module `changes` in `mirno-core`.
  Why: The brief lists a crate. Every step needs the store, the audit log and the connection of the service, so a crate of its own would only have passed them through. What can be judged without them is in `mirno-policy` and the drivers. (2026-12-23)
- No ESLint.
  Why: typescript-eslint does not support TypeScript 7 yet. `svelte-check` and strict TypeScript cover the types. (2026-12-22)
- CI starts by hand, for one system at a time. All checks run locally before a merge.
  Why: Runs on every push used up the monthly budget of a private repository. (2026-12-23)

## Contracts and the service

- Rust types in `crates/contracts` are the authoritative schema. ts-rs writes TypeScript, schemars writes JSON Schema.
  Why: One source for both languages; unknown fields are rejected at the boundary. (2026-12-22)
- One `Request`/`Response` pair for the renderer, a separate `ToolCall` for agents. Approval exists in neither.
  Why: The brief requires approval to be unreachable from chat, MCP and ordinary renderer content. (2026-12-22)
- A connection's revision moves on when its endpoint, user, TLS, SSH, secrets, environment or restricted columns change. Replacing a connection retires the old runtime under the map lock; running queries are stopped as `targetChanged`, sessions close and grants end. Renaming changes none of this.
  Why: The old check compared a revision held by the same object, so it could never differ. A retire flag plus a sweep closes the race between a save and a query that was already accepted. (2026-12-22)
- A new connection to an endpoint that already exists under another environment is allowed without a question.
  Why: Lowering the environment of an existing connection asks for confirmation. A second connection is a deliberate act with its own name and label, and agents need new access for it. (2026-12-22)
- A proposal changes state in one database transaction that names the state it expects. Everything else is a refusal.
  Why: Two callers that act at the same moment can no longer both succeed. Approving a change relies on it. (2026-12-22)
- Rules that depend on the environment are one table, `EnvironmentRules` in `crates/policy`, with a test that lists every environment.
  Why: They were spread over the service. A new environment now has to answer every question once. (2026-12-22)
- Stopping the service waits `limits.shutdown.workMs` for work in progress, on every host. It used to wait twice the metadata limit, 30 seconds.
  Why: The app exited after five seconds anyway, so the longer wait only reached the development bridge. Work is still told to stop. Only the wait for its answer is shorter. (2026-12-22)
- The event that starts an answer carries the question.
  Why: The reply to a sent question and the first event of its answer race, and the answer could be shown above the question. (2026-12-22)
- Every change to an answer in progress has a number, and a thread that is read reports the answer being written and the last change it holds.
  Why: A window that opens a thread halfway through an answer can tell which events it already has. Before, text could be lost or shown twice. (2026-12-22)
- A tool call waits until everything the agent said before it is in the message.
  Why: Text came through a queue and tool calls did not, so stored answers had them in the wrong order. (2026-12-22)
- After a lost link the window fetches everything again. A query that ran meanwhile shows its stored result, or is stopped and says so.
  Why: Its events are gone, so the window cannot tell how far it is. Only the browser version has a link that can be lost. (2026-12-22)
- A result carries the start of a long value. The whole text stays in the service with the kept result, up to `limits.longValues`, and `getCellValue` reads one of them. A paired program gets none.
  Why: Running the query again for one value could give another row, and sending every long text with every page would make scrolling slow. (2026-12-24)

## What an agent may read

- Every agent session needs a verified reader account, in every environment.
  Why: The brief rejects administrator accounts for autonomous reads and never falls back to a writer. (2026-12-22)
- Table and column scope for agents is enforced by the engine: by the authorizer on SQLite, by the account's privileges and the lock list on PostgreSQL and MySQL. The SQL classifier stays in front as defence in depth and for clear messages.
  Why: Three reviews in a row found ways to write SQL that a text-based check misreads. The engine knows what it is about to read. (2026-12-22)
- PostgreSQL and MySQL scope is enforced with account privileges plus the engine's own lock list, checked before rows leave the driver. Details are in `docs/server-engines.md`.
  Why: A grant names tables, but an account can usually read more. Locks show every table a statement really used, without asking people to create a role for each grant. (2026-12-22)
- For an agent on PostgreSQL, every word of the statement is compared with the functions of the connection's schema, and the database's own operators, casts, domains and policies are judged before each statement. This replaced a list of the calls found in the parsed statement.
  Why: The parser has its own node for forms such as `ceil(x)`, and `t.f` is a call without looking like one. A list of what was found can always miss something; a list of every word cannot. It refuses a column that shares its name with such a function. (2026-12-22)
- On MySQL, a statement is refused when its plan has a table without storage engine statistics.
  Why: Some information tables take no lock, so the lock list cannot show them, and a plan shows the alias instead of the table. Their missing statistics are the one trait they all share. (2026-12-22)
- A plan that fails and a plan that is refused get the same answer on MySQL.
  Why: Planning evaluates constant subqueries, so two answers would tell an agent what a table outside its access holds. How long the refusal takes can still show something, and the threat model says so. (2026-12-22)
- `ORDER BY` a name that is an output of the same query does not count as reading a whole row.
  Why: PostgreSQL, MySQL and SQLite look at outputs first. A real agent wrote such a query at once and was refused. (2026-12-23)
- Values from a server are bounded by what they become, not by what was sent. Rows are counted one by one while they are decoded.
  Why: Ten bytes from PostgreSQL can stand for a number with 131,072 digits, and 28 bytes for an array that takes minutes to walk. (2026-12-22)
- The SQL check names every clause and operator that its parser knows, without a rule for the rest.
  Why: An update of the parser can add one. Then the check does not compile, instead of letting it through. (2026-12-24)

## Asking a person

- Allowing agent access needs a native confirmation from the Rust host. The webview can deny on its own but can only request an allow.
  Why: The webview is untrusted input, so a compromised page must not be able to widen an agent's access. (2026-12-22)
- The access dialog uses `rfd` directly. Consent is only an exact press of Allow; every other result is a refusal. On Linux, Allow has the default focus.
  Why: The Tauri dialog plugin reports a dismissal with the second button's label, which made Escape look like consent. Linux backends do the same, so there the safe layout costs the safer default. (2026-12-22)
- Removing a connection, and lowering the environment from production or unclassified to a less protected class, each need a native confirmation from the host. Removal keeps threads and artifacts readable but nothing can run on them.
  Why: Both reduce protection or destroy configuration, so a compromised page must not be able to do them alone. (2026-12-22)
- A change outlives its connection too. Its receipt and SQL can still be read, its old values can be deleted, and an unknown outcome can be marked. It cannot be checked or reverted.
  Why: A receipt is the only record of what was saved, and these actions need no database. (2026-12-24)
- One access question at a time in an answer. However it ends without a yes, that also answers the same question that waited behind it.
  Why: An agent can call several tools at once. A second card could wait where nobody looks. (2026-12-23)
- A change is approved outside the window. The shared review card can show a change and send it back, and has no approval.
  Why: The card had a mode for approving, although a renderer must never approve. In the review window its button asks for the system dialog. (2026-12-23)
- A change that a person just asked for opens its review at once. Its tab says where it stands, and the review window closes after a change was saved.
  Why: The brief asks for a separate review and a native confirmation, not for a third question in the tab. (2026-12-24)
- Only production has the review window, and a connection without an environment counts as production. Elsewhere the rows are read and the system dialog asks at once. The service decides this from the environment, and a host whose dialog shows nothing keeps the window everywhere.
  Why: The owner found the window too much for Local. The dialog shows the rows itself and stays the only approval, so nothing that a web page can reach has grown. (2026-12-24)
- The tab of a change shows the old and new values first, for the first rows. The SQL is folded away, and copies are in a menu. Before the first preview nobody has read the old values, so the tab shows the SQL instead.
  Why: What changes is the one thing a person wants to know there. This replaces a tab without any values, which left only SQL and seven buttons. (2026-12-24)

## Database drivers

- `rusqlite` for SQLite, on dedicated threads.
  Why: It exposes the authorizer, progress and interrupt hooks that a safe reader needs. (2026-12-22)
- `tokio-postgres` and `mysql_async` instead of SQLx.
  Why: The lock check needs to run between preparing a statement and fetching its rows, and an SSH tunnel needs to supply the stream. SQLx exposes neither. (2026-12-22)
- SSH tunnels run inside Mirno with `russh`, not the system `ssh` command.
  Why: The host key is compared with the pin before any login, no SSH configuration file can change that, and PostgreSQL needs no local port. (2026-12-22)
- Driver failures carry a category (transport, SSH, TLS, login, database) set where the error is made. The check maps it to a step.
  Why: Matching message text breaks with every driver or server wording change. (2026-12-22)
- A reused database session is checked when it is taken out and replaced once if the server closed it. Tab sessions close after ten idle minutes, agent sessions are replaced after fifteen. Disconnect stops running queries.
  Why: A laptop that slept must not show an error for the first query, and rights that were taken away must not live on in a pooled session. (2026-12-22)
- A save keeps the learned database identity unless the endpoint changed (file, engine, host, port, database, schema, SSH host or port) or the person accepted a different database. The answer says `same` or `willBeLearned`.
  Why: A new environment, password or restricted column is not a new server. Wiping the identity on every revision would silently trust whatever answers next. (2026-12-22)
- What is kept of a SQLite file is its path, its number, the time it was made and its application id. The number of the disk counts only while a connection is open, or when the system gives no time.
  Why: macOS gives a disk another number at each start, so after a restart every SQLite database was refused. The owner's test found it. A deleted file's number is used again, and the time it was made tells the two apart. (2026-12-26)
- A save that accepts another database carries the `identityToken` of the report that showed it, and the service stores that value as the database the connection expects.
  Why: A flag only forgot the old database, so whichever database answered next was learned. The token binds the acceptance to what the person was shown. (2026-12-22)
- The names of SQLite functions a read may call come from one list, in `crates/policy`. What only the engine allows, or only the policy, is named beside it with the reason.
  Why: The driver had a copy, and the two had drifted apart. (2026-12-23)
- A virtual table whose module fails is listed without columns. Any other error while the catalog is read ends the reading.
  Why: One broken table must not hide the rest, and a stop must not look like a table without columns. (2026-12-23)
- The identity of a MySQL connection is the server and the database, as on PostgreSQL.
  Why: Two databases on one server looked the same, so moving a connection from one to the other went unnoticed. (2026-12-22)
- A person can read with an account that could do more. Only agents and paired programs need one that can only read.
  Why: The session is read-only on the server either way. The window blocked these runs from before servers were supported, while the setup window said that they work. (2026-12-24)
- Reaching a server, the SSH login and the login to the database each have a time limit of their own, and a connection as a whole has their sum. The limits are in the driver, in `net/limits.rs` and `limits.rs`, and not in `config/defaults.json`.
  Why: One limit for all of it ended slow SSH logins and named the wrong part. The numbers belong to a protocol and carry their reason beside them. What a person can notice as a rule of the app stays in the config file. (2026-12-25)
- Every address of a host name is tried. The next one starts beside the first after a short silence.
  Why: A name such as `localhost` often has an IPv6 and an IPv4 address, and the server listens on one of them. (2026-12-25)
- Streams to one server share one SSH login, and a cancel uses the login that is open.
  Why: A second login took as long as the first, so a cancel came late, and some hosts allow only a few at once. (2026-12-25)
- A table of the index says that it has a restricted column, also when the database does not list that column. Statements that Mirno writes then name the columns they read. An agent does not hear of a column it cannot see.
  Why: MySQL leaves a column out of the list when the account has no right to it. Mirno took the list for complete, asked for every column, and the server refused the whole statement. (2026-12-27)

## Changing data

How it works is in [Changing data](changes.md).

- Reviewing a change is a surface of its own, like adding a connection: `ReviewRequest`, the Tauri command `review_request`, a window labelled `review`. It can ask for approval. Only the system dialog of the host gives it.
  Why: The main window shows text that agents wrote, so it must not be able to reach an approval. (2026-12-23)
- What is approved is a set of keys, old values and new values that the service read, and never the proposed SQL.
  Why: Running the SQL again could touch other rows than the ones a person saw. (2026-12-23)
- A preview is kept in memory only, and an approval takes it out before anything else happens.
  Why: Then it works once, whatever fails afterwards, and a restart leaves nothing that can still be approved. (2026-12-23)
- A row is compared as a whole before it changes, not only in the columns of the change.
  Why: A person decided on the row they saw. Another column can be the reason for the decision. (2026-12-23)
- A conflict names the columns outside the change that somebody else changed. Each row of a change keeps a short mark per column for that. The marks decide nothing: whether a row is as it was is still told by the digest of the whole row.
  Why: "The row changed" next to two equal values left a person with nothing to look for. (2026-12-24)
- The way back and a pending receipt are forced to disk before the commit. A receipt that is still pending at the next start becomes unknown.
  Why: After a crash Mirno cannot tell whether the commit arrived. Saying so is the only true answer, and trying again could change data twice. (2026-12-23)
- Checking an unknown outcome shows counts and decides nothing.
  Why: Another program can have written the same values. (2026-12-23)
- Edited cells become one `UPDATE` that is proposed like any other. The window sends the result, the row, the column and the text, and the service finds the table and the key.
  Why: A second way to write would need a second review. The window cannot name a table or a key, so it cannot name a wrong one. (2026-12-23)
- Whether a result can be edited is read from the statement that gave the rows. Anything that is not plainly one table is read-only, with the reason.
  Why: A database does not always say where a column comes from, and the three do not agree. A wrong guess would change another row than the one a person sees. (2026-12-23)
- Edited cells are kept in the window only, and closing asks once.
  Why: They belong to rows that are not kept either. After a restart nobody could say which rows they were for. (2026-12-23)
- On a server, an approved change is made by a second account that the person adds to the connection. Without one the connection only reads. SQLite has no accounts, so the authorizer of its connection does that work.
  Why: The account that reads every day should not be able to write. If Mirno has a mistake, the server still refuses. (2026-12-23)
- The account for changes is checked at every sign-in and may not own or create anything. If it does not fit, checking the connection warns and does not fail.
  Why: Rights change after setup. Reading does not depend on this account. (2026-12-23)
- The password for changes is a secret of its own, bound to its own user and server.
  Why: Then neither password can ever be sent for the other account or to another server. (2026-12-23)
- The server compares whole rows and sends a digest of each value. Mirno does not fetch the columns that are not changed.
  Why: The comparison needs to know that a value is the same, not what it is. (2026-12-23)
- A revert is a proposal with its own preview, approval and receipt.
  Why: It changes data like any other change, so nothing about it may be easier. (2026-12-23)
- A test on a dump is a proposal of its own, for the dump. The change it tries out only refers to it.
  Why: It writes to a database, so it needs the same review, approval and receipt. With one proposal for both, an approval for the dump could be taken for one of production. (2026-12-23)
- Starting a test ends the preview of the change.
  Why: The brief wants a fresh preview of production after a test. The rows can change while a person looks at the dump. (2026-12-23)
- What came of a test is shown as a note, never in green, and says that it approves nothing. The review compares keys and old values, not new values.
  Why: The brief calls it evidence only. New values follow from the old ones, and a time stamp would differ every time. (2026-12-23)
- Before a test looks up its rows, both databases are asked who they are. When they are the same, or production does not answer, nothing is tested.
  Why: A connection can be marked as a dump and lead to production. The mark is what a person typed, and the identity is what the server says. (2026-12-23)
- Tables with triggers, generated columns, or references to a changed column are refused, not handled.
  Why: Their effects reach rows that the review does not show and the way back does not hold. (2026-12-23)
- Changes started on SQLite. PostgreSQL and MySQL gave a reason until their own writer passed the same tests.
  Why: The brief enables updates only for each verified capability. (2026-12-23)
- On MySQL a trigger is found by its locks and by the number of written rows, at the write and not in the preview.
  Why: Only an account that may create triggers can see them, and an account with that right is refused. (2026-12-23)
- On MySQL a table is only changed when both accounts can read it as a whole, so a table with a restricted column is not changed there.
  Why: A trigger that sets a column of its own row takes no lock and is not counted. Only reading every column back finds it, and a restricted column that an account may read is no longer restricted. (2026-12-23)
- On MySQL any warning of the server refuses a change.
  Why: Where an `UPDATE` would fail, a `SELECT` only warns and guesses. The review would show the guess. (2026-12-23)
- Changes on MySQL need the settings that keep a finished change after a crash. Mirno reads them and does not try to set them.
  Why: A receipt says that a change was made. Only an administrator can change these settings, for the whole server. (2026-12-23)
- A column that MySQL sets by itself on every change is part of the review, with the time of the preview.
  Why: Otherwise the review would leave out a value that changes, and the revert would not put it back. (2026-12-23)
- The left pane lists all changes of a project.
  Why: A change that a person wrote and a revert belong to no thread, so closing the tab would have hidden the receipt and its revert. (2026-12-23)
- What may happen to a change in each of its states is one table in the service, and what a state means for the windows is one table there. Neither compiles until a new state is answered for.
  Why: The same questions were answered in eight places, and a new state could be forgotten in one of them. (2026-12-24)
- Only one system dialog is on the screen at a time, also when nobody waits for its answer any more. An approval that comes too late is answered with a notice that nothing was done.
  Why: A dialog cannot be taken off the screen by Mirno. Two of them could be mixed up, and a late press would otherwise look like an approval. (2026-12-24)
- Changes are offered only on the server versions they were tested on, PostgreSQL 18 and MySQL 8.4. Every other accepted version only reads and says why. A version is added to `CHANGE_VERSIONS` of its driver after the server tests passed on it.
  Why: The brief wants no untested way to write to production. The price is that a way back cannot be used after the server was upgraded to a version that was not tested. (2026-12-24)
- A row that a conflict showed is let go after the same days as the way back of a change.
  Why: It holds old values of the table. Nobody needs them for longer than the change itself. (2026-12-25)
- A change is not reverted once one of its columns is restricted.
  Why: The review of the revert would show the values that nobody may see any more. (2026-12-25)
- SQLite runs an update as `UPDATE OR ABORT`, whatever the table says about conflicts.
  Why: A table with `ON CONFLICT REPLACE` deleted another row to make room, and nobody had reviewed that. (2026-12-25)
- A date that MySQL fills in for a new row follows the time zone of the server.
  Why: The preview compared it in the zone of the session, so a correct row was taken for a changed one. (2026-12-25)

## Adding a connection

- Adding a connection is a separate trusted surface: its own `SetupRequest`/`SetupResponse`, its own Tauri command `setup_request`, a second window labelled `setup` with its own capability. The ordinary `Request` gains only `OpenSetup`; `ToolCall` gains nothing.
  Why: A secret must be typeable somewhere. Keeping that to one window and one contract means no ordinary request, tool call, response or event can carry one, and a contract test enforces it. (2026-12-22)
- Secrets (database password, SSH key passphrase) go setup window, service, operating system credential store (`keyring`, behind a trait). The service answers only `notSet`, `stored`, `sessionOnly`, `missing` or `unavailable`. If the store is down, the person may keep a secret for the session only; it is never written to SQLite, files, logs or error text.
  Why: The renderer, the logs and the database file are all places a secret can leak from. The credential store is built for it. (2026-12-22)
- A stored password is bound to the engine, host, port, user, the SSH host, port, user and pinned host key, and the TLS policy with its CA file. A passphrase is bound to the key file and the SSH host, port and user, not to the host key. The binding is stored sealed with the secret and compared when it is read. A change, or a mismatch on read, means `missing`; `keep` is refused whenever a secret is held, even if the store could not be read at start.
  Why: Behind a tunnel `localhost:5432` is a different server for each SSH host, and a changed CA decides who may answer. A passphrase only unlocks the key on this computer and never reaches the SSH host, and the pin check already stops an impostor, so a re-key should not ask for it again. (2026-12-22)
- A store that cannot be read is `unavailable`, not `missing`.
  Why: The secret may be fine. Saying it is gone would make people retype it, and saving with a new one could replace a good one. (2026-12-22)
- Check connects for real as the metadata role and reports step by step. It stops before login when an SSH host key is unknown or changed and shows its fingerprint. Failures are told apart as SSH, certificate, login, database or connection by the category the driver sets where the error is made, never by reading its message.
  Why: People fix a certificate, a password and a firewall differently, and trusting a host key on first sight is a decision only the person can make. (2026-12-22)
- For PostgreSQL and MySQL the check also returns a script a database administrator can run to create a read-only account. Mirno never runs that script. The password is a placeholder that is not valid SQL until replaced, and restricted columns become column-level grants. If the catalog cannot be read, no script is given.
  Why: The account is what really limits an agent, so Mirno helps people create the right one without ever holding an administrator login. (2026-12-22)
- A name that is taken is `NAME_TAKEN`. `CONFLICT` means only that what the person looked at has changed.
  Why: The window offered to discard input and reload for both, which is wrong for a name. (2026-12-22)
- The credential store is needed only for a secret that is written to it. One that has to go is removed at once if the store is open, and otherwise at the next start, also when its connection was removed in the meantime.
  Why: A locked store kept people from clearing a password or replacing it for the session, which are the two ways out of a locked store. (2026-12-25)
- The engine of a saved connection cannot change. The service refuses it, and so does a connection URL in the window.
  Why: What Mirno learned about the database, its access and its history belong to that engine. (2026-12-25)
- A check counts for the environment too, not only for the address and the account.
  Why: An account for changes may add and delete rows on Local only, so the same account can fit one environment and not another. (2026-12-25)
- The window and the service read the same cases for what a field accepts, in `tests/shared/input-rules.json` and `tests/shared/hidden-characters.json`.
  Why: The window had a shorter list of hidden characters and knew fewer spellings of this computer. Two lists written by hand drift apart. (2026-12-25)
- A new connection is made in three steps: connect, say what the database is, decide what agents may do. A stored one is edited on one page.
  Why: The owner found the questions about access on a local database needless and wanted that decided when the connection is added. One long form asked for everything at once. (2026-12-25)
- The first step connects before it goes on. After a failed check the person can go on without.
  Why: A wrong password is easiest to fix where it was typed, and the third step needs the names of the columns. A server that is off must not stop anyone from saving its address. (2026-12-25)
- The first step has a button that only tests the connection. How it ended stands beside the buttons, and going on after a good test does not connect again.
  Why: The owner wants to see that a connection works before going on. The form is longer than the window, so an answer at its end is out of sight. (2026-12-26)
- The form asks how to reach the server first: address, password, SSH tunnel, encryption. The account for changes comes last.
  Why: A tunnel decides whether anything connects at all. The second account is for later. (2026-12-26)
- Enter presses the main button of each step and of each welcome screen, also from a choice. It never answers a question for the person, and a key that is held down counts once. Buttons, the script and the column search keep Enter for themselves.
  Why: The owner expects to go through with Enter alone. The steps open on a choice, where Enter did nothing. What agents may do starts at the answer that asks first, so a press too many opens nothing. (2026-12-26)
- What a database is has no answer chosen in advance. A test copy counts as a production dump until the person says it holds no production data.
  Why: The answer decides the rules. A wrong guess to the safe side costs a question, and one to the other side costs data. (2026-12-25)
- Columns to hide are ticked in a list of what the check found, and names like `password_hash` are ticked already for a new connection. The words are in `config/defaults.json`.
  Why: A name typed by hand can be misspelled, and then hides nothing without a word. (2026-12-25)
- Outside Production, Mirno creates the two accounts itself when a connection is saved, with the login the person typed. It uses that login once and never keeps it. Where the rules of Production hold, the script stays the only way, and the service refuses anything else.
  Why: With the login people have for their own database, every agent was refused until someone ran a script. The owner found that too much setup. Agents still get an account that can only read, so no rule was relaxed. (2026-12-26)
- The passwords are random and go to the credential store only. PostgreSQL gets a verifier in place of the password. Without the store no account is created.
  Why: A password that is kept for one session would leave an account behind that nobody can use. (2026-12-26)
- Accounts that Mirno made are replaced when they are made again, and removed when the save fails. Accounts of other people are never changed. Removing a connection leaves its accounts on the server.
  Why: By then Mirno no longer has a login that could remove them. The names carry an ending of their own, so two connections never share one. (2026-12-26)
- When `PUBLIC` may write on PostgreSQL, the refusal says so and names the first objects. An agent gets the reason without the names. Mirno does not take the rights away.
  Why: Mirno had just made a reader and then said that this account can change data, and nobody could tell where to look. An agent must not learn of tables it was not given, and other programs may rely on the rights. (2026-12-28)
- A database on this computer needs no system dialog, neither to let agents read without asking nor to create accounts. Another computer's server does, and so does everything behind an SSH tunnel.
  Why: The person has just answered the same question in the window, and the owner found the second one too much. An address that belongs to a tunnel does not say where the database is. (2026-12-26)
- Behind an SSH tunnel Mirno asks the SSH host for `127.0.0.1` and then `::1` when the server is named `localhost`. It never sends the name.
  Why: The SSH host could take the name for another machine, and Mirno protects the way to `localhost` less than the way to another computer. (2026-12-28)
- A login method that makes the MySQL library panic is caught and refused like any other method Mirno does not support.
  Why: A server, or anyone on an unencrypted way to it, can ask for it. Support for it would only serve MariaDB, which Mirno refuses. (2026-12-28)
- When the certificate of a server on this computer is not trusted, the test offers to connect without encryption. It is never chosen for the person.
  Why: Local servers make certificates that nobody signed, and the way out was further down in the form. (2026-12-26)
- A person can choose to connect unencrypted to a server on another computer. It is never preselected, an address with `sslmode=disable` does not choose it, and the test warns each time. There is still no way to encrypt without checking the certificate.
  Why: Many developers work with servers that offer no encryption and that they cannot change. The owner decided that Mirno has to reach them. The error now says that the server offers none, since the old one named no cause. (2026-12-28)
- Over such a connection the password itself is never sent: not as plain text, and on MySQL not encrypted for a key that the server hands in. Many MySQL 8 accounts can then sign in only while the server remembers an earlier login.
  Why: Anyone on the way could make that request, or hand in a key, and would then have the password. The owner chose the refusal over a warning. (2026-12-28)
- The choice to connect unencrypted belongs to one server and one way to it. The form takes it back when either changes or another SSH host key is accepted, and a connection that agents read without asking needs the system dialog again when it loses its encryption.
  Why: Trust in one network says nothing about another. (2026-12-28)
- A server that is reached unencrypted is named "Unencrypted: host:port" in the review window and in every system dialog that names a server, in every environment. Production may use such a connection.
  Why: Someone on the way can change what is written, and the person who approves a change is the one who has to know. (2026-12-28)
- A PostgreSQL connection can be added without naming a database. Mirno signs in through `postgres`, lists the databases that the login can open, and the person ticks the ones they want.
  Why: A server of dumps has dozens of databases, and each one meant typing the address and the password again. (2026-12-29)
- Each ticked database is a connection of its own, and the server is only a name they are listed under.
  Why: History, access for agents and the identity that is compared before each query all belong to one database. A connection that moved between databases could run a query on the wrong one. (2026-12-29)
- A new address or login on one database reaches the others of that server that used the same one before. Those with a login of their own keep it.
  Why: A changed password would otherwise be typed once for each database. (2026-12-29)
- Databases that are added together get no accounts made by Mirno and no reading without a question. Both are set for each one afterwards.
  Why: One yes must not open many databases that the person did not look at one by one. (2026-12-29)
- A person can choose for a PostgreSQL connection that new copies replace the database. A copy counts when the system identifier, the role of the server and the name are the same. It is off at first, and refused on production and unclassified connections.
  Why: A dump that is made anew each day gets another OID, so Mirno stopped every day. On MySQL the name already decides, so this makes the two alike where a person wants it. (2026-12-29)
- With a new copy the access that a person gave when asked ends, in the same step that makes the copy the known one. The table definitions are read again and the results of the older one say so. The revision stays, so open tabs go on.
  Why: Access was given for what the person knew. The tabs still mean the same database to them, and copying each one every morning would teach people to click without reading. (2026-12-29)
- A question about access that is open when a new copy is found ends. Access is stored only while the connection still reaches the database that was known when it was asked for, in one step.
  Why: The yes would come after the access to the old copy had ended, and count for the new one. (2026-12-29)
- What a person has seen of a server's databases adds up over all its logins, and names that Mirno refuses are never counted as new.
  Why: A login that sees fewer databases made the others look new again, and a name like `pg_archive` stayed news for good because nobody can find it in the list. (2026-12-29)
- Mirno keeps no idle session on such a connection.
  Why: PostgreSQL refuses to drop or rename a database while a session is open, so Mirno would have broken the job that makes the copy. Each query pays for a new connection instead. (2026-12-29)
- Mirno asks a server for its databases while it reads table definitions, and shows how many are new and which are gone. It adds and removes none by itself, and leaves out the names of new ones in the main window.
  Why: What is in Mirno is what a person picked. A database that is gone for an hour while it is made again must not lose its history. (2026-12-29)
- Databases added from a stored connection get its label, such as Local or Production, and the window names that label before they are added.
  Why: The label decides which rules hold. A live database added beside a local one would get the loose ones without anybody noticing. (2026-12-29)
- After a database was added, the setup window offers to open it, or the first of several. Enter does that, and **Close** leaves the current database as it is.
  Why: The main window stayed on the old database, and the person had to look for the new one. It is not opened by itself, because someone who adds ten databases may be in the middle of something else. (2026-12-29)
- The setup window only asks for that. The service tells the main window, which comes forward and makes the choice like one from the picker.
  Why: The current database is chosen in one place, and the window that takes passwords gets no say over tabs and questions. (2026-12-29)

## What Mirno stores

- What people and agents write is encrypted value by value inside Mirno's own SQLite file, through two SQL functions that only that connection has. The key is made by Mirno and kept in the system's credential store. SQLCipher is not used.
  Why: The brief asks for it. SQLCipher would replace the SQLite library for everyone's databases too, because one process can hold only one. Values are bound to their row and column, so they cannot be moved. (2026-12-22)
- Without a credential store, conversations and SQL go to tables in memory with the same names, and the window says so. If the key is gone, the old file is copied aside before Mirno starts empty. Writes to databases, when they arrive in M4, must refuse to start unless content is kept.
  Why: The brief: no secure storage, no sensitive persistence. Using the same names keeps one path for every query. Copying costs disk space but destroys nothing. (2026-12-22)
- A column of text in Mirno's own file is either encrypted or named in a test as harmless.
  Why: A new column cannot be left in plain text by accident. (2026-12-22)
- A stored change, its receipt and its way back carry the number of their format. A test compares the form with a pinned copy and reads one sample of every state.
  Why: Renaming a field in the code changed what old files mean, and nothing said so. A way back that cannot be read is a change that cannot be undone. (2026-12-24)
- A stored change that cannot be read is left out of a list, with a line in the log that does not quote it. It is never overwritten.
  Why: One such record kept Mirno from starting. (2026-12-24)

## Agents that Mirno starts

- Agents a person installed are started as their own unmodified program, once for each answer.
  Why: Nothing runs between answers, and stopping leaves nothing behind. A key for each session and ending the process group follow T3 Code. No code was taken. (2026-12-23)
- Claude Code is spoken to through its JSON lines and not through its SDK.
  Why: The SDK would bring Node into the app. (2026-12-23)
- Mirno keeps the conversation and repeats it to the agent. The agent's program saves nothing.
  Why: There is no second, unencrypted copy. (2026-12-23)
- `mirno-mcp` reaches the app through a private socket and not through a local port.
  Why: Every user and every website of the computer could try a port. (2026-12-23)
- A key opens one connection, and only for the process group it was made for.
  Why: Other programs of the same user can read the environment it is passed in. (2026-12-23)
- An agent that Mirno starts gets text only.
  Why: Claude Code hands `structuredContent` to the model. (2026-12-23)
- The descriptions of the tools are the comments on `ToolCall`.
  Why: One place to change them, next to the arguments they describe. (2026-12-23)
- The app looks for programs after it has opened, and tells the window with an event.
  Why: Asking a program for its version and sign-in can take seconds. (2026-12-23)
- Codex runs through `codex app-server` with `isolatedDynamicTools`, and calls Mirno's tools over the same pipe.
  Why: It is the one way Codex offers a session without its own tools and the person's settings. It needs no socket and no key. (2026-12-23)
- A session of Codex is stopped when it asks for anything but Mirno's tools, or reports a kind of step that Mirno does not know.
  Why: A new kind of work in a later version must not pass unseen. The cost is that such a version can need an update of Mirno. (2026-12-23)
- A program gets the common variables of the environment and its own, not those of the other agent.
  Why: Each needs to know where its own settings are, and nothing about the other. (2026-12-23)
- A model that an agent does not list any more is refused before anything is sent.
  Why: The answer came from another model without a word. (2026-12-23)
- The models and their thinking levels come from the programs. The settings hold none.
  Why: The list for Claude Code in the settings lacked a model that Claude Code offered. (2026-12-25)
- Agent, model and thinking level are chosen in one list at the message field. It shows the first few models of each program and folds the others.
  Why: Two bare dropdowns showed names such as "default". The programs list up to 14 models, with the current ones first. (2026-12-25)
- A model takes one row in that list, and its description is a hint. The models a person used last stay among the few that show.
  Why: With two lines for each, the owner had to scroll to the models they use most. (2026-12-25)
- A thinking level is kept as the word the program uses. Mirno shows it with a capital letter, or with the name in `agents.effortNames`.
  Why: Codex says that its levels are open. A fixed set would hide a new one. (2026-12-25)
- One connection, or one answer of Codex, may have `link.callsWaitingMax` calls open. A call counts until its answer is written, and a refusal is written before the next call is read.
  Why: A program that never reads its answers would otherwise fill the app's memory. (2026-12-23)
- A provider can name the questions it is made for. The window suggests those first.
  Why: The simulated agent has fixed answers and could not answer what the window suggested. (2026-12-22)
- When another agent takes over, Mirno drafts the summary itself. It holds questions and queries, and no answers.
  Why: People often switch because the first agent cannot answer any more. An answer can hold values the new provider was never allowed to get. (2026-12-23)
- A summary goes along only after a person opened it. It is kept with their message, for that agent only.
  Why: Nothing is forwarded silently. A retry after a failed answer still has it. (2026-12-23)
- The program of an agent is picked in a file dialog of the system. The window cannot send a path.
  Why: A window that could name a program could start any file on the computer. (2026-12-23)
- A picked program that is gone is not replaced by one that Mirno finds.
  Why: The person said which one they want. Another version or sign-in would answer without a word. (2026-12-23)
- An agent that ends without a word and without using a tool has failed, not answered.
  Why: The conversation showed nothing at all, and a changed program would have gone unnoticed. (2026-12-24)
- On Windows an agent runs in a job of its own, and a key is only good for members of that job. The libraries are `process-wrap` and `win32job`.
  Why: Windows has no process groups. Whatever a member starts is a member too, and the system ends them all when Mirno goes, also after a crash. (2026-12-27)
- On Windows an agent is not asked to stop. Its input ends, it gets the usual moment, and then its job is ended.
  Why: There is no request that a program without a window would get. (2026-12-27)
- A batch file is no program of an agent on Windows. The file dialog refuses one, and Mirno finds only `.exe` files.
  Why: The shell of Windows reads the arguments of a batch file again, by other rules. (2026-12-27)
- On Windows the link is a named pipe with a new random name for each run, made for this user only. A file in the private folder holds the name and a proof, and `mirno-mcp` sends its key only to a pipe that shows the proof.
  Why: Any program can make a pipe with a name that is free, and would be given the key. It cannot read the proof. (2026-12-27)

## Programs a person pairs

- A person starts a pairing in Mirno and confirms it there. The other program is given a key file and no code to type.
  Why: Nothing outside Mirno can bring up the dialog, so nobody can be worn down by requests. (2026-12-23)
- The key of a paired program is in a private file and not in the credential store.
  Why: Any program of the user can start `mirno-mcp`, which would read the store for it. The file also works on Linux without a secret service. The key reads nothing by itself. (2026-12-23)
- Each connection of a paired program is a caller of its own and starts without access.
  Why: Several agents can run in one editor. What one was allowed is not for the next. (2026-12-23)
- A paired program is bound to one project and is told nothing about others.
  Why: A list of connections can say a lot about a company. (2026-12-23)
- A question to a person outlives the call that asked it. One can be open for each connection.
  Why: Hosts give up after a minute or so. Without this the answer would be lost and the question asked again. (2026-12-23)
- A no to a paired program counts for a while, for all its connections.
  Why: Agents try again. Without this a person could be asked until they give in. (2026-12-23)
- A paired program can bring the window forward only a few times a minute.
  Why: It takes the screen from what the person is doing, and a text in a database could steer an agent to do it again and again. (2026-12-23)

## Views in other programs

- `mirno-mcp` shows the same tools whether it speaks to the app, to sample data or to a closed app. The list is made from `ToolCall`, and what the view receives is a contract like any other message.
  Why: A host keeps the list it got first, so it must not depend on whether Mirno was open. (2026-12-23)
- The view writes numbers, dates and sizes as the window does, not in the language of the host.
  Why: The same result must read the same in both places. (2026-12-23)
- The rows of a view in another program are fetched by the view with a ticket. The agent's call holds only a text and the ticket.
  Why: T3 Code keeps the whole answer of an agent's call in its own database. Rows in it would stay there after access was taken back. (2026-12-23)
- The view is announced to every program, not only to those that say they show views.
  Why: Claude Code does not pass on what the app around it can show. A program without views still gets the text. (2026-12-23)
- A view uses the chart rules of the app, without the chart library.
  Why: One chart must mean the same in both places. The library would make the view many times larger. (2026-12-23)

## The window

- The window keeps the state of every project it has shown, one object each, instead of clearing and loading on a switch.
  Why: A late answer lands in the project it was asked for, and text, results and running queries are still there on the way back. (2026-12-22)
- The host owns closing a window. On `CloseRequested` it holds the close and tells the page through a channel the page opened with `watch_close`. The page answers with `answer_close`: "close" ends its own window, "stay" keeps it. A page that does not answer within `windows.closeAnswerMs` loses the vote and the window closes. Quitting closes the setup window and then the main window by the same path. Each command acts on the window that called it.
  Why: Nobody owned closing before: the page asked itself, `window.close()` does nothing in some webviews, and the title bar skipped the page altogether. One owner means unsaved input is asked about once, secrets are dropped only when the window goes, and a hung page can always be closed. (2026-12-22)
- On macOS, Quit is Mirno's own menu item and asks the windows like a close button does.
  Why: The standard item ends the process without asking any window. Quit from the Dock and logging out still do that, because the window library offers no way to hold them. At most the last half second of typing, and an unsaved connection form, can be lost there. (2026-12-22)
- On macOS, Close Window is Mirno's own menu item with ⇧⌘W. ⌘W goes to the page, which closes a tab.
  Why: ⌘W closes a tab in every program with tabs. Here it closed the window with all of them. (2026-12-24)
- The window's state has one owner per subject in `apps/desktop/src/lib/state`: connections, threads, access requests, proposals, query tabs and running queries. `app.svelte.ts` only creates them and passes events on. The life of a run and of a closing tab are plain functions without Svelte.
  Why: One file held all of it, and every change touched it. The two lifecycles are where the races were, and as plain functions they can be tested step by step. (2026-12-22)
- Text from a database or an agent is shown through `inert`, which turns control characters and characters that change the reading direction into visible codes. Copying gives the exact text.
  Why: Such a character can make a name read as another one, for example in a question about access. (2026-12-23)
- When only the latest answer counts, `Latest` decides it. Where an error is shown is decided in `AppState.report`. Why a query cannot run is decided in `runBlock`.
  Why: Each of these was written again wherever it was needed, a little differently every time. (2026-12-23)
- No Tailwind, although the brief names Tailwind 4. Colours, sizes and spacing are CSS variables in `colors.css` and `tokens.css` in `packages/views/src/theme`, and components have their own styles.
  Why: It was installed and hardly used, so there were two ways to style one thing. (2026-12-22)
- Buttons and fields are the classes in `packages/views/src/theme/controls.css`, in a CSS layer between the reset and the components. Both windows and the shared views use them. An unavailable button has a dashed edge.
  Why: Each window had its own copy and they had drifted apart. A component's own style wins without a stronger selector. Colour alone does not show that a button is unavailable. (2026-12-22)
- What an event brings while a list is being fetched is laid over the answer.
  Why: The answer can be older than the event, and a saved change went back to waiting for review. (2026-12-24)
- A cell opens a list only when the definition of its table lists the values: a boolean, an enum, or a check that is nothing but a list. Everything else stays a field. The list comes from the service, and the database still decides at the preview.
  Why: A list that was read wrongly would keep a person from a value that the database takes. Values that happen to be in the rows say nothing about what is allowed. (2026-12-24)
- The open cell editor is in a second row with the number of the row it edits.
  Why: A table for screen readers may hold only rows. The editor lay beside them, outside any cell. (2026-12-24)
- Results have a minimum height, and a short window scrolls the editor and the results together.
  Why: At 200% zoom the bars took all the height, and not one row showed. (2026-12-24)
- When there is no room, the name of a connection is cut. Its environment and what is allowed there never are.
  Why: Long names lay over each other and pushed the environment out of the window. (2026-12-24)
- One click on a table in the Explorer reads its first rows. The arrow opens its columns, and a button its structure.
  Why: That is what a person expects of a list of tables. The read is bounded and cannot change anything, like any other. (2026-12-24)
- The Explorer lists functions, types and sequences in groups below the tables, and only where the database has them. The code of a view, a function or a trigger is read when a person opens it, and is not kept.
  Why: Code can be long and can hold secrets. Mirno shows it and never runs it from there. (2026-12-24)
- An agent sees the names and arguments of functions, never their code, and no check rules.
  Why: Both can contain values. What an agent needs to write a query is the definition of a table. (2026-12-24)
- The relationship map has its own small layout instead of a graph library. A table stands left of the ones it points at, and tables without a foreign key stand below. At most 60 are drawn, and those with the most connections stay.
  Why: Foreign keys of real schemas are mostly layers. A library would cost more than the rest of the window for a better drawing of the few that are not. (2026-12-24)
- A map is drawn only from foreign keys. The list beside it says the same in words.
  Why: A guess from column names would look like a fact. (2026-12-24)
- A click on a table keeps it and the tables next to it. Another click walks on, **Back** takes a step back, and **Show all tables** brings the rest at the size it had. **Show rows** and **Structure** stand above the map for the table it is about.
  Why: The owner could not follow one table among 60. A click used to open the structure, which the Explorer does as well. (2026-12-26)
- A table opened from the Explorer shows its rows, with the SQL on one line above them. **Edit SQL** opens the editor. So does a result opened from a conversation, with its parameters below that line. A tab a person writes in still shows SQL and result together.
  Why: The owner found that too much asked for attention at once. Someone who clicks a table wants its rows, and someone who opens an answer wants the answer. This departs from "Show SQL and results together by default" in section 03 of the design language, for these two cases. (2026-12-24)
- The window starts as a conversation, with one question field in it. The tabs of SQL and data come to the middle when somebody opens one, and the conversation moves to a column beside them. **Show only the conversation** and **Tabs** go back and forth.
  Why: The owner wants the agent to be the main thing in Mirno. Section 03 of the design language has the tabs in the middle and the conversation at the side, always. (2026-12-24)
- A result of the agent is a card in the conversation, with its database, its number of rows, its time, and its first rows or its chart. It waits there until somebody presses **Open**.
  Why: The answer belongs where the question was asked. Data that opened by itself would take the window from a person who is reading or writing. (2026-12-24)
- The card shows the version of the result its message names, read from the same place as the tab. It draws nothing while that version is in front.
  Why: A copy could differ from what ran. The same chart twice side by side only distracts. (2026-12-24)
- The **Chart** tab asks an agent. One button leaves the choice to it, a few name what the columns allow, and a field takes the person's own words. The form is folded away below, and stands alone when no agent can be asked.
  Why: The owner wants the agent to do the work and the person to check it. The form made a person do the agent's part. (2026-12-24)
- What the agent prepares stands in the tab it was asked from, and the conversation does not open for it. While the conversation is open beside it, only the chart stands in the tab, and the words and the question about access stand in the conversation.
  Why: The answer belongs where the question was asked, and nothing is said or asked twice. (2026-12-24)
- The agent draws from its own query, in a tab of its own. It cannot change the chart of a person's tab.
  Why: An agent may use only results it made, and a chart mostly needs a query of its own shape. (2026-12-24)
- The agent comes first in six more places: a query that failed, an empty SQL tab, rows to change, a plan, the structure of a table, and a change to review. Each has a button or two and one field for the person's own words. Everything can still be done by hand, and stands alone when no agent can be asked.
  Why: The owner wants the agent to do nine tenths of the work, and the person to check and approve. (2026-12-24)
- Such a button sends the one thing it stands beside: the statement with its values and its error, the name of the table, or the SQL of the change. The line below the button says so. It needs no grant and gives none, so whatever the agent reads after that is checked as always.
  Why: Pressing the button is the person sharing that text. The agent would otherwise ask for access to words the person has just sent it. (2026-12-24)
- SQL that names a restricted column is not sent, and neither is an error, or a label or value of a parameter, that names one. The check is a search for the word, also in comments. An attached tab whose parameters name one goes along without its SQL.
  Why: A statement that does not parse cannot be judged in any other way. Refusing one too many costs less than a name that got out. (2026-12-24)
- A corrected query runs in a tab of the agent. It comes into the person's editor only with **Run it here**, in the place of the statement that failed. If that was edited in the meantime, it goes below.
  Why: The text in the editor belongs to the person. (2026-12-24)
- What the agent says about a change stands below its buttons. It approves nothing, and it is told not to call a change safe.
  Why: An answer that grows must not move a button that decides. Advice that sounds like an approval would take the place of looking. (2026-12-24)
- A new run puts away what the agent said about the last one. It stays in its thread.
  Why: Advice about an older statement would stand beside the new result. (2026-12-24)
- In a tab, an answer shows the drafted change or the last result, and words alone where an explanation was asked for. What the agent looked up on its way stays in the conversation, and its tabs close when the answer ends, unless the person looked at them. Notes about access that a local database gives by itself stand below the answer, once.
  Why: The real Claude Code looks around before it answers. Five questions left nine tabs open, and the lookups pushed the answer out of sight. (2026-12-24)
- A question about the rows of one table takes the name of the table along with the tab.
  Why: `SELECT *` reads the restricted column too, so the SQL of the tab is held back. The agent then did not know which table the person was looking at. (2026-12-24)
- The request for access folds its columns into one line, which says how many it includes.
  Why: With 27 columns, Deny and Allow were out of sight below the list. (2026-12-24)
- On a connection marked Local, an agent asks once in a conversation. The yes covers the definitions and read-only queries on every table, and ends with the grant, after `grants.defaultTtlSeconds`. The card and the system dialog both say so. Restricted columns stay closed, changes need their review, paired programs are asked as before, and so is every other environment.
  Why: The real Claude Code asked three times in one short conversation about a local database. The owner chose one question. A paired program has no conversation, and Mirno cannot see where it sends what it reads. (2026-12-24)
- The person can let agents in Mirno read a connection without asking. It is offered only on a connection marked Local and holds until it is changed. When the database is not on this computer, a system dialog confirms it once. The dialog comes again when the address changes, another database is accepted or a hidden column is shown. Connections that exist keep asking.
  Why: The owner did not want the question on local databases. Rows leave the computer without another question, so the window alone cannot turn it on, and a yes for one database is no yes for another. (2026-12-25)
- That choice answers the question with a grant and does not go around it. Paired programs ask as before.
  Why: Everything that reads already checks grants, so there is no second path. Mirno cannot see where a program sends what it reads. (2026-12-25)
- A connection can be closed to agents and programs. They do not see it in the list, and a call that names it is refused.
  Why: Until now the person could only say no each time. (2026-12-25)
- The rows of a table are drawn in a layer that cannot make its pane scroll.
  Why: In a pane that is a part of a pixel smaller than measured, the scrollbars came and went without end, and the page stopped following. (2026-12-24)
- The buttons are made from the columns and from the rows that are loaded. They never name a restricted column, or one whose name could be read as a sentence.
  Why: The words on the button go to the agent as the person's own. (2026-12-24)
- An attached tab tells the agent the types of its columns and its SQL. An agent that sends data off the device gets the SQL only if it may already read every row the SQL reads. SQL that names a restricted column, or is longer than 8,000 characters, never goes along. The agent is told that it is missing.
  Why: Without the SQL the agent has to guess what the person looks at. But SQL can hold values, so it is treated like rows. (2026-12-24)
- Without an agent that can be asked, the window starts on the tables and SQL.
  Why: Mirno has to work without an agent, and an empty conversation nobody can use is a dead end. (2026-12-24)
- Beside a table the conversation stays closed until **Ask** opens it. A first question takes the tab in front along, and that can be taken off before sending. Once a person has opened or closed the pane, that decides.
  Why: Someone who clicks a table wants its rows. (2026-12-24)
- Who answers and what leaves the device stand at the question field.
  Why: That is where a person decides to send something. At the top of the pane it was read once and then overlooked. (2026-12-24)
- Each region says a fact once, at the control it matters for. A shortcut is named in the menu or the tooltip of its command, and help comes when somebody turns to the thing it helps with.
  Why: The database was named some eleven times in one window, and lines of help stayed long after they were read. The name stays where something can go wrong: in the title bar, on the tab, on Run, and at the message to the agent. (2026-12-24)
- Only the main button of a region is filled. A chosen tab has ink and a grey line.
  Why: When everything has the colour, nothing stands out. Targets keep their tones, because those are a warning. (2026-12-24)
- The number of rows is written above the grid only when some are missing or filtered out.
  Why: The line with **Table** and **Chart** has the count. A second time, only a difference is news. (2026-12-24)
- Where a result came from is behind **Details**, beside its number of rows: when it ran, on which database, its version, who asked and the note of the agent. Three things show without it: that the SQL was edited since, a date when the rows are not from today, and rows that were cut off.
  Why: The owner found the line below each result strange. It was always there, and it mostly said what the window says already. (2026-12-24)
- Tabs keep their width and the strip scrolls.
  Why: A tab always has to show its name and the database it is on. Squeezed tabs cut both. (2026-12-24)
- A result of an agent never comes to the front. Its tab is marked as new until somebody looks at it.
  Why: It must not replace what a person is typing in. (2026-12-24)
- Rows that were read before a change on the same connection say so and offer to run again.
  Why: They may no longer be true. The window does not know which table a change was on, and a warning too many costs less than one too few. (2026-12-24)
- The question about access names restricted columns and offers no checkbox for them.
  Why: They are always hidden from agents. A checkbox says that there is something to choose. (2026-12-24)
- A receipt says where a change ran, not what the connection allows.
  Why: "Read only" next to "Changed 3 rows" reads as a contradiction. (2026-12-24)
- There is no command that runs a whole script.
  Why: Mirno runs one statement at a time, so the command could only ever refuse. (2026-12-24)
- The head of a table shows the type of a column below its name.
  Why: It decides how a value compares and sorts, and it was only to be found in the structure. (2026-12-24)
- A theme is data: a name, light or dark, and one colour for each token. Mirno's two themes and the four flavours of Catppuccin come with it, and a person can add more from a JSON file of colours. `colors.css` is written from the data by a test.
  Why: The dark values were kept twice by hand, and a second theme would have made it three times. (2026-12-24)
- One function, `themeProblems`, decides whether a theme may be used. It runs in a test on every theme that comes with Mirno, and on a file before it is added. A theme that fails is refused, not adjusted. A Catppuccin colour that fails is changed in lightness only, with the reason beside it.
  Why: Where a query runs must be readable in every theme, and a rule kept in two places drifts. (2026-12-24)
- A person chooses a mode, one light theme and one dark theme.
  Why: Following the system keeps working with any theme. (2026-12-24)
- A theme is copied as JSON, not saved as a file.
  Why: The window has no right to write files. A save dialog needs a command in the host. (2026-12-24)
- Rows are saved as a file by the service, from the rows it kept. A window names a result and a format. The person names the file in a system dialog, and the window is told its name without the folder.
  Why: The window keeps having no right to write files, and it cannot put anything else in one. (2026-12-24)
- CSV has two kinds: with every value as it is, and for spreadsheets with an apostrophe before text that could run as a formula. It also stands inside a text, after a semicolon, a bar, a tab or a line break. JSON keeps every digit of a number.
  Why: One file cannot be both exact and safe to open in a spreadsheet. Some computers split a CSV file at the semicolon and do not see the quotes then. (2026-12-24)
- A file is written at the chosen place itself, without a second file beside it.
  Why: The system dialog allows the one file that was picked. On a Mac another one in the same folder can make the system ask. (2026-12-24)
- The cell in use stays in view when the grid gets smaller. Its row and its column are kept separately, and only if they were in view before.
  Why: The inspector opens under the grid and hid the value it shows. A row that a person scrolled away from must not jump back. (2026-12-24)
- The tab strip ends with a list of all open tabs. Its button says "new" when a tab that is out of view has a result nobody has looked at.
  Why: A strip that scrolls hides tabs, and a result that arrives in the background must be found without scrolling. (2026-12-24)
- A question goes to the connection of the tab in front, for a change as for a query. The current one counts only when the tab names none.
  Why: With a change on Production in front, the pane named another database than the window did. Reading is still asked for per connection. (2026-12-24)
- A project has one current database, for the Explorer, for new tabs and for questions. Open tabs keep theirs.
  Why: The Explorer had a choice of its own, so it could show one database while questions went to another. (2026-12-29)
- There is one picker of databases. It opens from the top of the project pane and from the name under the message field, and a database picked there is the one the next question goes to, until another tab comes to the front.
  Why: There were two menus for two choices, and the name under the message field looked like a button and was none. With 25 databases the last ones were below the edge of the window. (2026-12-29)
- The picker names the label once for a server when all its databases share it, and on each of them when they do not.
  Why: The same words on 25 rows hid the names. A database with another label must stand out. (2026-12-29)
- The button at the top of the project pane says the name and the environment. What is allowed there stands in the picker, under the message field and above each tab.
  Why: All three together take more than the width of the pane, and broke into three lines. (2026-12-29)
- The picker keeps its height while a person searches in it.
  Why: Under the message field it opens upwards. With a shorter list the search field moved down below the fingers, or the picker went to the other side of the button. (2026-12-29)
- A search field is part of the picker only from a certain number of databases on. The number is in the defaults.
  Why: With three of them it is one more thing to look at. The arrow keys work either way. (2026-12-29)
- Enter in the search for databases of the setup window picks the one that is left. With several left it goes to them and picks none.
  Why: The first of several is a guess, and a database that was picked by mistake is added with the others. (2026-12-29)
- Showing a closed tab again is a request of its own, `openArtifact`. Reading a tab changes nothing.
  Why: The window brought tabs back without telling the service, which then refused to run them. (2026-12-24)
- Deleting a thread leaves its open tabs open.
  Why: They stayed on the screen but could not run, and were gone after a restart, with any SQL written in them. (2026-12-24)
- There are nine kinds of chart: bars, lines, areas, stacked bars, shares of 100%, scatter, histogram, heatmap and a single number. There is no pie chart.
  Why: The question decides the picture. Shares as bars can be compared, slices cannot. (2026-12-24)
- A chart that would have too many categories, series or points is refused, with the limit and what to change in the query. Mirno never drops or adds up rows by itself to make a chart fit.
  Why: A chart that hides rows without a word is wrong. Only the query says what belongs together. (2026-12-24)
- Parts of a whole have a pattern as well as a colour, and values that do not fit inside a part are in the table and the tooltip. Negative values are never stacked.
  Why: Colour alone does not reach everybody, and a negative part has no place in a whole. (2026-12-24)
- The chart library is loaded with the first chart, and each window loads only its own code. A build stops when the library would be loaded at the start.
  Why: The library is larger than the rest of the main window. Every window carried it, and all of the main one, in memory. (2026-12-24)
- The first start is a welcome of four screens: what Mirno is, the agent, the first database, the first question. It shows once, only while there is no connection, and Help opens it again.
  Why: A new window full of empty lists did not say where to begin. One thing at a time, with a way past each screen, and no account. (2026-12-26)
- A question picked in the welcome goes into the message field. The person sends it.
  Why: Sending starts the agent on the person's own account and usage. (2026-12-26)
- The sample shop is a SQLite file that Mirno writes when a person picks it. It is Local, an agent asks before it reads, and removing the connection deletes the file.
  Why: Someone can look around before they trust Mirno with their own data. The same rules apply to it as to any connection, so nothing learned there is wrong later. The system dialog says that the file goes. (2026-12-26)
- The sample shop never joins a project that has a connection.
  Why: A new question goes to the first connection of the project in front, so it would have gone to the person's own database. (2026-12-26)
- The data of the sample shop comes from one SQL script and the date, without chance.
  Why: The questions Mirno suggests need an answer worth seeing on every computer and every day. (2026-12-26)
- A notification of the system says who asks for access, or that an answer is ready or failed. It comes only while no window of Mirno is in front, and never names a database, a question or a value.
  Why: An agent can wait for a person who is in another program. A notification can show on a locked screen. (2026-12-26)
- Rust sends the notifications with `notify-rust`, without Tauri's plugin for it.
  Why: The plugin uses the same library, and adds a script and commands to every page. Pages have nothing to send. (2026-12-26)
- The list of threads says "asks you" or "new" in words. "new" goes when the answer was on the screen.
  Why: A person who asked in two threads must see which one waits, and colour alone does not reach everybody. (2026-12-26)
- The main window opens where it was left, and always where a screen can show all of it. The place is a small file of its own beside the database.
  Why: The window opens before the service has started, and a screen can be gone the next day. (2026-12-26)
- Things that appear fade in, in the times of the design language, and nothing moves. They go at once.
  Why: A fade shows what is new without making anybody wait, and a button never moves under the pointer. (2026-12-26)
- While an agent works, one line says what it does now and for how long. A screen reader hears the step and not the seconds.
  Why: "Working" does not tell a slow query from a stuck one. (2026-12-26)
- A request for access never takes the focus. A shortcut goes to its answer, and starts at **Deny**.
  Why: A person who is typing must not answer by accident. (2026-12-26)
- SQL, names, values and timings are drawn in JetBrains Mono, which comes with Mirno. A person can choose the font of the system, another code font the system has, or one from a file, and a size for SQL. This replaces the system font that the design language names.
  Why: The owner asked for a nicer font and a choice. One font for all code keeps the window calm. (2026-12-26)
- A font of a person's own comes from its file. There is no field for a name.
  Why: The Mac's web view does not show fonts that a person installed for themselves, so a name would do nothing and give no reason. (2026-12-26)
- A font from a file must have letters of one width, and is not used for a change to review, a receipt, a request for access or in the connection window.
  Why: Plans line up by width. A font can draw any letter as any other, and Mirno can check colours but not letters. (2026-12-26)
- Every character is drawn as it is written. Only where SQL is typed, a person can have symbols such as != joined.
  Why: Fonts can draw two characters as one, and a person who reviews a change must see the ones that run. (2026-12-26)
- Every view of SQL watches the size of one hidden letter in its font, and measures its lines again when that changes.
  Why: The editor has no event for it. Its line numbers and cursor stayed where the old font had them. (2026-12-26)
- A database with 31 tables or more is first shown as up to 16 areas, larger where they hold more rows. A click opens an area to its tables. Foreign keys decide which tables belong together, and the first word of the name where a table has none.
  Why: 60 boxes say nothing about 300 tables. The areas are worked out from the index alone, so they need no agent and no extra read. (2026-12-26)
- A person can name an area. The name is kept with the table the area is known by, sealed like titles, and an area takes the name whose table it holds.
  Why: Areas are worked out anew each time, and another table can stand for one after the database changed. (2026-12-26)
- An agent can suggest names for areas without one. The map shows them, and nothing is kept until the person presses **Use these names**. The tool is not offered to paired programs.
  Why: A name on the map itself is easier to judge than a list. A paired program has no map to show it on. (2026-12-26)
- Names for areas are decided on the map alone. A conversation that holds a suggestion has **Show on the map**. A name of the person is never replaced by one, and **Undo** brings the names before back.
  Why: The same button in the conversation replaced names that the person had typed. One place cannot disagree with itself. (2026-12-27)
- Where the areas would need more than four rows, they are drawn small, with their name and their number of tables. An area opens at 80% or more, at its main table, and the button with the percent brings all of it into the window.
  Why: Beside the conversation, five of 16 areas were in sight, and the tables of an area opened at 64%, too small to read. (2026-12-27)
- The Explorer of a database with areas lists its tables by area, under the same names as the map. One button goes back to the list by name, and Mirno remembers it. The filter finds an area by its name.
  Why: 16 rows can be read and 300 cannot. A name is worth giving when it helps each time a table is looked for. (2026-12-27)
- A row can be followed from the grid: the arrow beside its number, the menu of a cell, or Alt+Enter. It opens as a card, with the rows that point at it on the left and the rows it belongs to on the right. A click goes on to one of those, and the way there stays above the card.
  Why: The map shows how tables connect. A person with a question about one customer wants the rows, without writing a join. (2026-12-27)
- To follow a row, the window sends only a result, the place of the row in it and a foreign key. The service takes the values from the rows it kept, writes the statement and runs it as a read of the person, with its own small limits.
  Why: There is no second path to a session, and no value makes a detour through the window. (2026-12-27)
- Rows that point here are read at once only where an index helps or the table is small, and for a limited number of tables. The others have a **Look** button and the reason.
  Why: One click must not start a slow read of a large table on a production server. (2026-12-27)
- A foreign key on a restricted column is not followed.
  Why: Looking for its value would say what it is. (2026-12-27)

## The website

- The website is one page, written into its file when it is built, in `apps/site`. It uses the tokens and parts of `packages/views`, and it can be read without scripts.
  Why: A page of its own would drift from the app. Files alone can be served by any host. (2026-12-24)
- One setting, `product.repository.public` in `config/defaults.json`, turns on every link to the repository, on the site and in the app, the update check, the commands to build Mirno and the list of documents.
  Why: The repository is private until the site goes live. Links that lead nowhere must not be shown, and must not be forgotten either. (2026-12-24)
- The site is made for Cloudflare. The repository has the headers, and nothing that publishes it.
  Why: The owner chose the host and has the domain. Publishing is a step of its own that a person takes. (2026-12-24)
- The site presents Codex as working. [`docs/capabilities.md`](capabilities.md) keeps saying that no real answer was seen.
  Why: The owner will test Codex before the site goes live. That test is on the list in the [README of the site](../apps/site/README.md). (2026-12-24)
- The site follows the light or dark setting of the system and has no switch. It stores nothing and asks no other host for anything.
  Why: A switch would have to be remembered. A site about care with data should not collect any. (2026-12-24)
- The pictures of the README and of the website come from one script that uses the real app. The numbers and versions on the site are compared with the documents in a test.
  Why: A drawn picture or a copied number can show something the app does not do. (2026-12-24)

## Development and tests

- Every state of the windows is checked for accessibility on four screens, with axe-core and checks of our own. See [`docs/accessibility.md`](accessibility.md).
  Why: What a check by hand finds comes back with the next change. axe-core does not look at the focus, at the edges of controls or at what lies outside the window. (2026-12-24)
- Scrolling is measured in the web engine of macOS and not in Chromium.
  Why: The app uses that engine. Numbers of another one say nothing about it. (2026-12-24)
- A development bridge serves the real service to a normal browser, restricted to synthetic fixtures. It is not part of the desktop build.
  Why: Browser automation can then test the same Rust path the app uses. (2026-12-22)
- The development bridge serves setup only for SQLite files in its own data folder and for the exact fixture servers it was started with, never SSH, with secrets held in memory. A page is the setup window when its address says `?surface=setup`, and it then asks for the `setup` surface in the websocket hello.
  Why: The bridge promises synthetic data only. Setup would otherwise let a page point it anywhere. (2026-12-22)
- The build of the window fails when the transport of the development bridge is in it.
  Why: A condition moved to another file was enough to ship it, and nothing said so. (2026-12-23)
- The desktop app does not depend on the development bridge. Sample data is its own crate, `samples`, behind a build feature that is on by default, and each host has its own start-up.
  Why: The app used the bridge crate only for its sample data, and took a web server along with it. (2026-12-22)
- Only `tauri.bundle.conf.json` asks for the bundled `mirno-mcp`.
  Why: Tauri refuses to compile without the file, and `cargo check` must work in a fresh checkout. (2026-12-23)
- `cargo test` writes the generated contracts below `target`. Only `pnpm contracts:generate` changes the tracked files.
  Why: Every test run rewrote 124 tracked files without formatting. (2026-12-22)
- `pnpm test:parity` sends the same requests to the real service and to the one in memory that the component tests use, and compares the answers, with the words of an error. A new kind of request does not compile until it has a step there or a reason to have none.
  Why: Tests against a stand-in prove nothing once the stand-in behaves differently. (2026-12-22)
- In the view for other programs, the class that keeps a component's styles to itself is named after the path of its file in the repository.
  Why: Svelte names it after the path from the folder the build is started in, or after the whole path. The built file is committed and compared, and was stale in every checkout but one. (2026-12-24)
- The list of all contract types is generated with them.
  Why: It was written by hand, with a script that checked it. (2026-12-24)
- What Tauri's own file repeats from `config/defaults.json` is compared in a test.
  Why: Tauri cannot read the defaults. (2026-12-23)
- The installed Codex is tested with a script as its model.
  Why: It shows what the real program sends and saves, without an account and without usage. (2026-12-23)
- What only Windows can show runs on a machine of GitHub, started by hand. It installs Mirno, opens it and removes it again. The install scripts of the agents run in a job that saves no cache.
  Why: There is no Windows computer for development. Nobody here has checked those scripts, so nothing they leave behind may reach what people download. (2026-12-27)
- The whole answers in `tests/agents` are the same for every agent.
  Why: A rule that holds for one agent and not for another would be a gap. (2026-12-23)
- What the installed Claude Code and Codex give to their model is tested, with a script as the model.
  Why: That a model gets no rows from a view depends on those programs. An update could change it. (2026-12-23)
- The known limits are listed once, in [`docs/capabilities.md`](capabilities.md). The account scripts in [`docs/accounts.md`](accounts.md) are written by the code that shows them in the app, and a test compares the two.
  Why: A list in two places was already different in one of them, and a wrong script for rights is worse than none. (2026-12-24)
- Sorting, filtering and paging a table from the Explorer write a new statement and run it, as a person would. The tab shows that statement, and the window reads its state back from the text.
  Why: Sorting 100 loaded rows of a large table looked like an answer about all of them. With the state in the statement, a tab is the same after a restart, and there is no second way to read rows. (2026-12-24)
- On PostgreSQL and MySQL that statement names the columns of a table that has a restricted one, without it.
  Why: The account has no right to that column, so the server refused `SELECT *`, and the table could not be opened at all. SQLite masks the value. (2026-12-24)
- Once a person edits that statement, sorting and filtering are about the loaded rows again.
  Why: Mirno cannot add to a statement of someone else without the risk of changing its meaning. (2026-12-24)
- A connection URL can be pasted as the host. A URL that asks for no encryption gets it only for this computer, and one that cannot be read is refused without repeating it.
  Why: Hosting services hand out URLs. They hold a password, and a setting in one must not weaken a connection unseen. (2026-12-24)
- A review is offered for statements that change rows, and not for those that change definitions.
  Why: Mirno offered it for statements it could never apply, and refused after the click. (2026-12-24)
- Rows can be added and deleted on Local connections only, with the review and the way back of an update. A Sandbox and a production dump do not count as Local.
  Why: The brief allows wider changes for local development, and nothing wider for production before separate safety tests. For the two others it says nothing, so they stay as they were. (2026-12-24)
- A row is deleted only when it can be put back exactly and no other row refers to it. A table with a restricted column keeps its rows.
  Why: A way back that restores less than was there is no way back, and a cascade would delete rows that nobody reviewed. (2026-12-24)
- What the database fills in for a new row is read back before the commit and kept as part of the change.
  Why: The key and the time are only known then. Without them a revert, or a check after a lost answer, could not find the row. (2026-12-24)
- The account for changes may add and delete rows only on a Local connection. Elsewhere an account that can is still refused.
  Why: The server is the last thing that stops a mistake of Mirno, so the account gets no right that the connection cannot use. (2026-12-24)
- On SQLite the read session allows the functions that a table calls for its defaults, such as `randomblob`. The SQL check still refuses them in a statement.
  Why: SQLite reports them on every read of such a table, so Mirno could not open a table with `DEFAULT CURRENT_TIMESTAMP` at all. (2026-12-24)
- A table from the Explorer reads its rows again after a change. Other results say that they are from before it.
  Why: A row that was just added was missing from its own table. A result of someone's own SQL is evidence of that moment and is not replaced unasked. (2026-12-24)
- While no agent can be asked, the window starts with how to get one: the command to install it, and once it is there the command to sign in. Mirno shows both to copy and runs neither.
  Why: The screen said that no agent was ready and not what to do. An installer from the network belongs in the hands of the person, and signing in stays with the provider. (2026-12-25)
- The command to sign in names the program with its folder.
  Why: The installers put it in `~/.local/bin`, which an open terminal often does not search yet. (2026-12-25)
- Mirno looks for agents again when its window comes to the front, only while it shows how to get one.
  Why: The person was in a terminal just then. At other times the look would start programs for nothing. (2026-12-25)
- When the chosen agent is not ready and another one is, Mirno offers the other and does not switch by itself.
  Why: Questions and rows would go to another company without a word. (2026-12-25)
- Mirno looks for a newer version when a person asks, or at the start once they turned that on. It installs nothing.
  Why: Mirno is described as quiet, and GitHub sees the network address of whoever asks. A program that replaces itself needs signed builds, which do not exist for Windows. (2026-12-25)
- The update check asks for the head of the page of the newest release and reads the version from the address it leads to.
  Why: It is one short question without a library for the web, and nothing from the network is shown but a version that could be read as one. (2026-12-25)
- The log file takes lines of Mirno's own code only, whatever `MIRNO_LOG` says, and of a panic only where it happened.
  Why: Libraries write SQL and values at their detailed levels, and the text of a panic can quote a row. The file is made to be shared. (2026-12-25)
- A problem report is text that the person reads and copies. Mirno never sends one.
  Why: No telemetry. What leaves the computer is what the person has seen. (2026-12-25)
- The window names a place of help and never an address or a path. The host knows both.
  Why: A window that could open any address could carry data out of the app. (2026-12-25)
- What is selected in a result ends when other rows take its place, as after a filter or another order.
  Why: A selection is a block of the screen. Kept over other rows, a copy or a deletion would take rows that nobody picked. (2026-12-25)
- A record that this version cannot read is left out with a line in the log. A message keeps its place and says why it is empty, and an access that cannot be read counts as not given.
  Why: One bad record must not cost a person the rest of their work or the start of the app. The form of everything that is stored is pinned by tests, so a change of it is noticed first. (2026-12-25)
- What differs between the engines for the service is answered in one place, `crates/core/src/engine.rs`.
  Why: The answers were spread over several files, so a fourth engine would have been found by its bugs. (2026-12-25)
- A host answers one kind of question, `Question`, and each has its own system dialog.
  Why: Every new question meant a new method in every host, also in the ones for tests. A question without a dialog now does not compile. (2026-12-25)
- What allowed a recorded action is a type, and the words in the store stay the same.
  Why: It was free text, so a typing mistake would have changed the history without an error. (2026-12-25)
