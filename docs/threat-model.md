# Threat model

Scope: Mirno v0.1, a desktop app with a local service, agent sessions and an MCP adapter. Status words are used strictly. **Enforced** means there is a control and a test. **Partial** and **Planned** mean what they say.

## What we protect

1. Rows and schema in production, above all from being changed without a specific approval.
2. Credentials for databases, SSH and providers.
3. Rows and restricted columns from reaching a model, a log or another host without permission.
4. The person's understanding of which database they are looking at and whether anything has happened.

## Data flow

```mermaid
flowchart LR
  subgraph Untrusted
    W[Webview]
    A[Agent CLI and model]
    H[External MCP host]
    D[(Database text and rows)]
  end
  subgraph Rust process
    S[Service: policy, sessions, grants]
    C[Native confirmation]
    R[(App metadata)]
    B[(Result store, memory only)]
  end
  K[(OS credential store)]
  W -- typed requests --> S
  A -- tool calls --> S
  H -- stdio adapter, local IPC --> S
  S -- allow access? --> C
  S -- restricted reader --> D
  S --> R
  S --> B
  S -.-> K
```

Everything in the untrusted group is input. Only the service opens database sessions and decides policy.

## Threats and controls

| #   | Threat                                                          | Control                                                                                                                                                                                                                                    | Status                                                                                                                                                                             |
| --- | --------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1   | Generated or injected SQL changes data                          | One statement, parsed and allowlisted; read-only connection; engine authorizer. No writer exists in this build.                                                                                                                            | Enforced for SQLite. PostgreSQL and MySQL arrive with M2.                                                                                                                          |
| 2   | An agent grants itself access                                   | No grant tool. The renderer can only ask; a native dialog decides.                                                                                                                                                                         | Enforced at the contract and by the native dialog, where only an exact press of Allow is consent. The dialog has not been seen on screen yet.                                      |
| 3   | A compromised webview approves a change                         | Approval is absent from the renderer's request type. It will live in a separate window.                                                                                                                                                    | Enforced by absence. Review window is M4.                                                                                                                                          |
| 4   | Text in a comment or row instructs the agent                    | Database text is delimited as data; tools stay within the grant whatever the text says.                                                                                                                                                    | Partial. Delimiting reduces the risk but cannot remove it. The grant is the real limit.                                                                                            |
| 5   | Restricted columns leak through `*`, an alias or a view         | Refused before execution when a query mentions one, or when that cannot be determined. In SQLite the engine also checks every column read against the grant.                                                                               | Enforced for SQLite: tests run hostile queries against the engine with the SQL check switched off. PostgreSQL and MySQL need database roles, which arrive with M2.                 |
| 6   | Work runs on the wrong database after switching                 | Every tab, job and result pins its target and revision.                                                                                                                                                                                    | Enforced.                                                                                                                                                                          |
| 7   | The file or server behind a connection is swapped               | Identity is checked before each execution.                                                                                                                                                                                                 | Enforced for SQLite.                                                                                                                                                               |
| 8   | Another local program talks to the service                      | MCP will use per-user IPC with pairing. The only listening port is the local end of an SSH tunnel for a driver that needs an address: loopback only, one connection, made by this process, and the port is held until the connection ends. | Pairing is M3. The tunnel port is tested on macOS. Its owner check has not run on Windows or Linux yet.                                                                            |
| 9   | A website reaches the development bridge                        | Loopback only, exact origin and host checks, per-run token, synthetic data only.                                                                                                                                                           | Development only.                                                                                                                                                                  |
| 10  | A runaway query exhausts the machine or server                  | Time, row, byte and concurrency limits, bounded result memory, cancellation.                                                                                                                                                               | Enforced for SQLite. A query that will not stop is given up one second after its deadline. SQLite memory is capped for the whole process, so one heavy query can make others fail. |
| 11  | Secrets or rows in logs                                         | Redacted audit events; sentinel values are scanned for in tests.                                                                                                                                                                           | Partial. Coverage grows with each output.                                                                                                                                          |
| 12  | A malicious dependency                                          | Lockfiles, licence review, least-privilege CI token.                                                                                                                                                                                       | Partial.                                                                                                                                                                           |
| 13  | Someone on the network reads or answers database traffic        | TLS always checks the certificate and the configured host name. Without TLS only a loopback host is accepted. An SSH host key must be pinned first, and is compared before any login is sent.                                              | Partial. Built and tested, but the PostgreSQL and MySQL drivers do not use it yet.                                                                                                 |
| 14  | A secret reaches a log, a file, a response or a model           | Secrets exist only in setup requests, the credential store and the memory of a connection that needs them. No response or event type can carry one, and `Debug` output hides them.                                                         | Enforced by a contract test over every request, response and event, and by sentinel scans of responses, events, store files and the write-ahead log. Memory is not zeroed.         |
| 15  | Someone reads Mirno's own file from a backup or another account | Conversations, SQL, titles, values, proposals and receipts are encrypted with AES-256-GCM. The key is in the system's credential store. Without a key they stay in memory.                                                                 | Enforced: tests search the file and its journal for what was written. The macOS Keychain itself has not been used in a test yet.                                                   |

## Limits we state openly

- Parsing SQL is defence in depth. The database account's own privileges decide what a query can really reach.
- An agent CLI may send what it is given to a remote model. Mirno shows this before sharing; it cannot control what the provider does afterwards.
- A person or program that already controls the user account can read what that account can read.
- Mirno's own file keeps the names of projects, connections, databases, tables and restricted columns, the times of threads, grants and audit events readable. The service needs them without a key.
- Text functions can still multiply sizes, for example by joining a long value to itself in several steps. The SQL check refuses only calls that ask for a large size outright. The time limit and the server's own limit on one value (1 GB on PostgreSQL, `max_allowed_packet` on MySQL) bound the rest.
