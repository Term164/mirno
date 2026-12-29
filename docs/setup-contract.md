# Setup contract

What the setup window sends and receives. The types are in `crates/contracts/src/setup.rs`, with generated TypeScript in `packages/contracts/src/generated`. The examples below are real: a test in `crates/core/tests/setup/contract_document.rs` sends each request to the service and fails if this file differs from what the service answers.

To refresh them after a change, run `MIRNO_WRITE_DOCS=1 cargo test -p mirno-core --test setup the_contract_document`, then `pnpm exec prettier --write docs/setup-contract.md`.

## Rules for the window

- Secrets travel only in `checkDraft` and `saveDraft`, as `{ "kind": "set", "value": "..." }`. They come back only as a state: `notSet`, `stored`, `sessionOnly`, `missing` or `unavailable`.
- `unavailable` means the credential store could not be read, for example because it is locked. The secret may be fine. Tell the person to unlock the store, then save again.
- `missing` means no secret is held for this server, user and route. Ask for it again.
- `changeUser` names the account that makes approved changes, on PostgreSQL and MySQL. Its password is `changePassword`, a secret of its own with the same rules. `CHANGE_PASSWORD_NEEDED` asks for it again. An account for changes that does not fit is a warning in the step `changeAccount`, because reading still works.
- A stored password belongs to the engine, host, port, user, SSH route with its pinned host key, and TLS policy it was entered for. Changing any of them needs the password again. An SSH key passphrase belongs to the key file and the SSH host, port and user.
- A connection keeps its engine. `checkDraft` and `saveDraft` refuse another one with `INVALID_REQUEST`.
- `saveDraft` answers `identity`: `same` when the database Mirno already knows stays the expected one, `willBeLearned` when the endpoint changed or the person accepted a different database.
- A check stops with `needsHostKey` before login when the SSH host key is not pinned. Show `hostKey.fingerprint`, and if the person accepts it, send the draft again with it in `ssh.hostKey`.
- Failures name the step that failed: `file`, `transport`, `sshHostKey`, `ssh`, `connect`, `tls`, `login`, `database`, `catalog`, `identity`, `agentAccess` or `changeAccount`.
- `agentReads` says what agents may do: `withoutAsking`, `ask` or `never`. `withoutAsking` is refused unless the environment is `local`. A save that lets agents read more without asking needs a native confirmation when the database is not on this computer: a new choice, another database, or a column that is no longer hidden.
- `accountCreation` in a report says whether the login may create accounts: `notChecked`, `possible`, or `impossible` with a reason. `saveDraft` with `createAccounts` then makes an account that can only read and one for changes, and keeps their names and passwords in place of the login. It is refused for `production` and `unclassified`, and without secure storage. On another computer's server it needs a native confirmation. `accounts` in the answer has the names, and `changeRefused` the reason when there is none for changes.
- `tables` in a report lists what a person can hide. Tables with one name in several schemas are one entry, because a column is hidden by the name of its table. `looksSensitive` is a suggestion made from the name.
- Removing a connection and approving a change to a protected one need a native confirmation. The window cannot give it.

## Examples

<!-- examples:start -->

### createProject

Creates a project the person's own connections live in.

Request:

<!-- request: createProject -->

```json
{
  "kind": "createProject",
  "name": "Billing"
}
```

Outcome:

<!-- outcome: createProject -->

```json
{
  "kind": "ok",
  "response": {
    "kind": "createProject",
    "project": {
      "id": "prj_example",
      "name": "Billing",
      "defaultConnectionId": null,
      "sampleData": false
    }
  }
}
```

### renameProject

Only projects the person made can be renamed.

Request:

<!-- request: renameProject -->

```json
{
  "kind": "renameProject",
  "projectId": "prj_example",
  "name": "Payments"
}
```

Outcome:

<!-- outcome: renameProject -->

```json
{
  "kind": "ok",
  "response": {
    "kind": "renameProject",
    "project": {
      "id": "prj_example",
      "name": "Payments",
      "defaultConnectionId": null,
      "sampleData": false
    }
  }
}
```

### loadDraft (new)

A new draft starts as `unclassified`. The window fills in the rest.

Request:

<!-- request: loadDraft (new) -->

```json
{
  "kind": "loadDraft",
  "projectId": "prj_example",
  "connectionId": null
}
```

Outcome:

<!-- outcome: loadDraft (new) -->

```json
{
  "kind": "ok",
  "response": {
    "kind": "loadDraft",
    "draft": {
      "connectionId": null,
      "projectId": "prj_example",
      "baseRevision": null,
      "name": "",
      "environment": "unclassified",
      "endpoint": {
        "kind": "postgres",
        "server": {
          "host": "",
          "port": 5432,
          "database": "",
          "schema": null,
          "user": "",
          "changeUser": null,
          "tls": {
            "kind": "verify",
            "caFile": null
          },
          "ssh": null
        }
      },
      "agentReads": "ask",
      "restrictedColumns": [],
      "followsReplaced": false
    },
    "secrets": {
      "password": "notSet",
      "changePassword": "notSet",
      "sshPassphrase": "notSet"
    },
    "sameServer": [],
    "projects": [
      {
        "id": "prj_other",
        "name": "Alpha",
        "defaultConnectionId": "con_other",
        "sampleData": false
      },
      {
        "id": "prj_example",
        "name": "Payments",
        "defaultConnectionId": null,
        "sampleData": false
      },
      {
        "id": "prj_test",
        "name": "Test",
        "defaultConnectionId": "con_local",
        "sampleData": true
      }
    ],
    "limits": {
      "nameMaxChars": 80,
      "projectNameMaxChars": 80,
      "hostMaxChars": 253,
      "identifierMaxChars": 128,
      "userMaxChars": 128,
      "pathMaxChars": 1024,
      "entryMaxChars": 1024,
      "restrictedColumnsMax": 200
    },
    "secureStorage": {
      "available": true,
      "reason": null
    }
  }
}
```

### chooseFile

The window gets the path and nothing else.

Request:

<!-- request: chooseFile -->

```json
{
  "kind": "chooseFile",
  "purpose": "caFile"
}
```

Outcome:

<!-- outcome: chooseFile -->

```json
{
  "kind": "ok",
  "response": {
    "kind": "chooseFile",
    "path": "/Users/me/certs/ca.pem"
  }
}
```

### chooseFile (dialog closed)

`path` is `null` when the person closes the dialog.

Request:

<!-- request: chooseFile (dialog closed) -->

```json
{
  "kind": "chooseFile",
  "purpose": "sqliteFile"
}
```

Outcome:

<!-- outcome: chooseFile (dialog closed) -->

```json
{
  "kind": "ok",
  "response": {
    "kind": "chooseFile",
    "path": null
  }
}
```

### checkDraft (connected)

A real connection as the metadata role. `accessScript` is the script for the administrator.

Request:

<!-- request: checkDraft (connected) -->

```json
{
  "kind": "checkDraft",
  "draft": {
    "connectionId": null,
    "projectId": "prj_example",
    "baseRevision": null,
    "name": "Billing replica",
    "environment": "production",
    "endpoint": {
      "kind": "postgres",
      "server": {
        "host": "db.test",
        "port": 5432,
        "database": "app",
        "schema": null,
        "user": "reader",
        "changeUser": null,
        "tls": {
          "kind": "verify",
          "caFile": null
        },
        "ssh": null
      }
    },
    "agentReads": "ask",
    "restrictedColumns": [
      {
        "table": "accounts",
        "column": "recovery_code"
      }
    ],
    "followsReplaced": false
  },
  "secrets": {
    "password": {
      "kind": "set",
      "value": "a-password-typed-in-the-window"
    },
    "changePassword": {
      "kind": "keep"
    },
    "sshPassphrase": {
      "kind": "keep"
    }
  }
}
```

Outcome:

<!-- outcome: checkDraft (connected) -->

```json
{
  "kind": "ok",
  "response": {
    "kind": "checkDraft",
    "report": {
      "outcome": "connected",
      "steps": [
        {
          "step": "transport",
          "status": "passed",
          "message": "Encrypted. Mirno verifies the certificate and the host name."
        },
        {
          "step": "tls",
          "status": "passed",
          "message": "The certificate and the host name check out."
        },
        {
          "step": "login",
          "status": "passed",
          "message": "Signed in."
        },
        {
          "step": "catalog",
          "status": "passed",
          "message": "Read 3 tables and views."
        },
        {
          "step": "identity",
          "status": "passed",
          "message": "Mirno will remember this database the first time it uses the connection."
        },
        {
          "step": "agentAccess",
          "status": "passed",
          "message": "Agents may use this account once you grant them access."
        }
      ],
      "hostKey": null,
      "server": {
        "serverVersion": "fake 1",
        "database": "main"
      },
      "identity": "willBeLearned",
      "identityToken": "fp-db.test:5432",
      "agentAccess": {
        "kind": "allowed"
      },
      "accountCreation": {
        "kind": "impossible",
        "reason": "This login cannot create accounts on the server."
      },
      "databases": null,
      "newDatabases": [],
      "tables": [
        {
          "name": "accounts",
          "columns": [
            {
              "name": "id",
              "looksSensitive": false
            },
            {
              "name": "email",
              "looksSensitive": false
            },
            {
              "name": "country",
              "looksSensitive": false
            },
            {
              "name": "recovery_code",
              "looksSensitive": true
            }
          ]
        },
        {
          "name": "events",
          "columns": [
            {
              "name": "id",
              "looksSensitive": false
            },
            {
              "name": "account_id",
              "looksSensitive": false
            }
          ]
        },
        {
          "name": "v_accounts",
          "columns": [
            {
              "name": "id",
              "looksSensitive": false
            },
            {
              "name": "code",
              "looksSensitive": false
            }
          ]
        }
      ],
      "accessScript": {
        "kind": "script",
        "sql": "CREATE ROLE \"mirno_reader\" LOGIN PASSWORD <REPLACE_WITH_A_STRONG_PASSWORD> NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS;\nGRANT CONNECT ON DATABASE \"app\" TO \"mirno_reader\";\nGRANT USAGE ON SCHEMA \"public\" TO \"mirno_reader\";\nGRANT SELECT (\"id\", \"email\", \"country\") ON TABLE \"public\".\"accounts\" TO \"mirno_reader\";\nGRANT SELECT ON TABLE \"public\".\"events\" TO \"mirno_reader\";\n",
        "notes": [
          "Mirno never runs this script. Give it to your database administrator.",
          "The script creates the account mirno_reader. Replace <REPLACE_WITH_A_STRONG_PASSWORD> with a strong password, then enter that user and password in Mirno.",
          "Each table that has a restricted column gets a column list without it. Tables created later need another grant.",
          "Views are not granted, because a view can show a restricted column with its owner's rights.",
          "Mirno refuses an account that can create objects. Before PostgreSQL 15 every role may create in the public schema; if Mirno refuses this account for that reason, your administrator has to revoke CREATE on that schema from PUBLIC.",
          "Only the tables the checked account could see are listed. A table created later needs its own grant."
        ]
      },
      "changeScript": {
        "kind": "script",
        "sql": "CREATE ROLE \"mirno_writer\" LOGIN PASSWORD <REPLACE_WITH_A_STRONG_PASSWORD> NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS;\nGRANT CONNECT ON DATABASE \"app\" TO \"mirno_writer\";\nGRANT USAGE ON SCHEMA \"public\" TO \"mirno_writer\";\nGRANT SELECT (\"id\", \"email\", \"country\"), UPDATE (\"id\", \"email\", \"country\") ON TABLE \"public\".\"accounts\" TO \"mirno_writer\";\nGRANT SELECT, UPDATE ON TABLE \"public\".\"events\" TO \"mirno_writer\";\n",
        "notes": [
          "Mirno never runs this script. Give it to your database administrator.",
          "The script creates the account mirno_writer. Replace <REPLACE_WITH_A_STRONG_PASSWORD> with a strong password, then enter that user and password in Mirno as the account for changes.",
          "Each table that has a restricted column gets a column list without it. Tables created later need another grant.",
          "Views are not granted, because a view can show a restricted column with its owner's rights.",
          "Mirno refuses an account that can create objects. Before PostgreSQL 15 every role may create in the public schema; if Mirno refuses this account for that reason, your administrator has to revoke CREATE on that schema from PUBLIC.",
          "Only the tables the checked account could see are listed. A table created later needs its own grant."
        ]
      }
    }
  }
}
```

### checkDraft (failed)

The last step says what failed. Here the login.

Request:

<!-- request: checkDraft (failed) -->

```json
{
  "kind": "checkDraft",
  "draft": {
    "connectionId": null,
    "projectId": "prj_example",
    "baseRevision": null,
    "name": "Billing replica",
    "environment": "production",
    "endpoint": {
      "kind": "postgres",
      "server": {
        "host": "db.test",
        "port": 5432,
        "database": "app",
        "schema": null,
        "user": "reader",
        "changeUser": null,
        "tls": {
          "kind": "verify",
          "caFile": null
        },
        "ssh": null
      }
    },
    "agentReads": "ask",
    "restrictedColumns": [
      {
        "table": "accounts",
        "column": "recovery_code"
      }
    ],
    "followsReplaced": false
  },
  "secrets": {
    "password": {
      "kind": "set",
      "value": "a-password-typed-in-the-window"
    },
    "changePassword": {
      "kind": "keep"
    },
    "sshPassphrase": {
      "kind": "keep"
    }
  }
}
```

Outcome:

<!-- outcome: checkDraft (failed) -->

```json
{
  "kind": "ok",
  "response": {
    "kind": "checkDraft",
    "report": {
      "outcome": "failed",
      "steps": [
        {
          "step": "transport",
          "status": "passed",
          "message": "Encrypted. Mirno verifies the certificate and the host name."
        },
        {
          "step": "login",
          "status": "failed",
          "message": "The server refused the login."
        }
      ],
      "hostKey": null,
      "server": null,
      "identity": "notChecked",
      "identityToken": null,
      "agentAccess": {
        "kind": "notChecked"
      },
      "accountCreation": {
        "kind": "notChecked"
      },
      "databases": null,
      "newDatabases": [],
      "tables": null,
      "accessScript": {
        "kind": "unavailable",
        "reason": "The table list could not be read, so Mirno cannot write the grants. Fix the connection and check again."
      },
      "changeScript": {
        "kind": "unavailable",
        "reason": "The table list could not be read, so Mirno cannot write the grants. Fix the connection and check again."
      }
    }
  }
}
```

### checkDraft (host key to confirm)

The check stops before login. Put `hostKey.fingerprint` in the draft's `ssh.hostKey` to accept it.

Request:

<!-- request: checkDraft (host key to confirm) -->

```json
{
  "kind": "checkDraft",
  "draft": {
    "connectionId": null,
    "projectId": "prj_example",
    "baseRevision": null,
    "name": "Tunnel",
    "environment": "production",
    "endpoint": {
      "kind": "postgres",
      "server": {
        "host": "db.test",
        "port": 5432,
        "database": "app",
        "schema": null,
        "user": "reader",
        "changeUser": null,
        "tls": {
          "kind": "verify",
          "caFile": null
        },
        "ssh": {
          "host": "jump.test",
          "port": 22,
          "user": "me",
          "hostKey": null,
          "auth": {
            "kind": "agent"
          }
        }
      }
    },
    "agentReads": "ask",
    "restrictedColumns": [],
    "followsReplaced": false
  },
  "secrets": {
    "password": {
      "kind": "keep"
    },
    "changePassword": {
      "kind": "keep"
    },
    "sshPassphrase": {
      "kind": "keep"
    }
  }
}
```

Outcome:

<!-- outcome: checkDraft (host key to confirm) -->

```json
{
  "kind": "ok",
  "response": {
    "kind": "checkDraft",
    "report": {
      "outcome": "needsHostKey",
      "steps": [
        {
          "step": "transport",
          "status": "passed",
          "message": "Encrypted. Mirno verifies the certificate and the host name."
        },
        {
          "step": "sshHostKey",
          "status": "needsConfirmation",
          "message": "This is the first time Mirno sees this SSH server. Compare its fingerprint with the one your administrator gave you, then accept it."
        }
      ],
      "hostKey": {
        "algorithm": "ssh-ed25519",
        "fingerprint": "SHA256:AbCdEfGhIjKlMnOpQrStUvWxYz0123456789+/AbCdE",
        "pinnedFingerprint": null
      },
      "server": null,
      "identity": "notChecked",
      "identityToken": null,
      "agentAccess": {
        "kind": "notChecked"
      },
      "accountCreation": {
        "kind": "notChecked"
      },
      "databases": null,
      "newDatabases": [],
      "tables": null,
      "accessScript": {
        "kind": "unavailable",
        "reason": "The table list could not be read, so Mirno cannot write the grants. Fix the connection and check again."
      },
      "changeScript": {
        "kind": "unavailable",
        "reason": "The table list could not be read, so Mirno cannot write the grants. Fix the connection and check again."
      }
    }
  }
}
```

### saveDraft

The password is stored; the answer says only that. `identity` tells whether the known database is kept (`same`) or learned again (`willBeLearned`).

Request:

<!-- request: saveDraft -->

```json
{
  "kind": "saveDraft",
  "draft": {
    "connectionId": null,
    "projectId": "prj_example",
    "baseRevision": null,
    "name": "Billing replica",
    "environment": "production",
    "endpoint": {
      "kind": "postgres",
      "server": {
        "host": "db.test",
        "port": 5432,
        "database": "app",
        "schema": null,
        "user": "reader",
        "changeUser": null,
        "tls": {
          "kind": "verify",
          "caFile": null
        },
        "ssh": null
      }
    },
    "agentReads": "ask",
    "restrictedColumns": [
      {
        "table": "accounts",
        "column": "recovery_code"
      }
    ],
    "followsReplaced": false
  },
  "secrets": {
    "password": {
      "kind": "set",
      "value": "a-password-typed-in-the-window"
    },
    "changePassword": {
      "kind": "keep"
    },
    "sshPassphrase": {
      "kind": "keep"
    }
  },
  "acceptDatabase": null,
  "keepSecretsForSessionOnly": false,
  "createAccounts": false
}
```

Outcome:

<!-- outcome: saveDraft -->

```json
{
  "kind": "ok",
  "response": {
    "kind": "saveDraft",
    "connection": {
      "id": "con_example",
      "projectId": "prj_example",
      "name": "Billing replica",
      "environment": "production",
      "dialect": "postgres",
      "revision": 1,
      "endpoint": "db.test:5432",
      "database": "app",
      "missing": false,
      "newOnServer": 0,
      "permission": "readOnly",
      "agentReads": "ask",
      "userDefined": true,
      "status": {
        "kind": "disconnected"
      },
      "capabilities": {
        "introspection": {
          "kind": "disabled",
          "reason": "Connect to the database first."
        },
        "cancellation": {
          "kind": "disabled",
          "reason": "Connect to the database first."
        },
        "safeReads": {
          "kind": "disabled",
          "reason": "Connect to the database first."
        },
        "explain": {
          "kind": "disabled",
          "reason": "Connect to the database first."
        },
        "transactionalWrites": {
          "kind": "disabled",
          "reason": "Connect to the database first."
        },
        "recovery": {
          "kind": "disabled",
          "reason": "Connect to the database first."
        }
      }
    },
    "secrets": {
      "password": "stored",
      "changePassword": "notSet",
      "sshPassphrase": "notSet"
    },
    "revisionChanged": false,
    "identity": "willBeLearned",
    "accounts": null,
    "sameServer": null
  }
}
```

### loadDraft (existing)

A saved connection never comes back with its secret, only its state.

Request:

<!-- request: loadDraft (existing) -->

```json
{
  "kind": "loadDraft",
  "projectId": null,
  "connectionId": "con_example"
}
```

Outcome:

<!-- outcome: loadDraft (existing) -->

```json
{
  "kind": "ok",
  "response": {
    "kind": "loadDraft",
    "draft": {
      "connectionId": "con_example",
      "projectId": "prj_example",
      "baseRevision": 1,
      "name": "Billing replica",
      "environment": "production",
      "endpoint": {
        "kind": "postgres",
        "server": {
          "host": "db.test",
          "port": 5432,
          "database": "app",
          "schema": null,
          "user": "reader",
          "changeUser": null,
          "tls": {
            "kind": "verify",
            "caFile": null
          },
          "ssh": null
        }
      },
      "agentReads": "ask",
      "restrictedColumns": [
        {
          "table": "accounts",
          "column": "recovery_code"
        }
      ],
      "followsReplaced": false
    },
    "secrets": {
      "password": "stored",
      "changePassword": "notSet",
      "sshPassphrase": "notSet"
    },
    "sameServer": [],
    "projects": [
      {
        "id": "prj_other",
        "name": "Alpha",
        "defaultConnectionId": "con_other",
        "sampleData": false
      },
      {
        "id": "prj_example",
        "name": "Payments",
        "defaultConnectionId": "con_example",
        "sampleData": false
      },
      {
        "id": "prj_test",
        "name": "Test",
        "defaultConnectionId": "con_local",
        "sampleData": true
      }
    ],
    "limits": {
      "nameMaxChars": 80,
      "projectNameMaxChars": 80,
      "hostMaxChars": 253,
      "identifierMaxChars": 128,
      "userMaxChars": 128,
      "pathMaxChars": 1024,
      "entryMaxChars": 1024,
      "restrictedColumnsMax": 200
    },
    "secureStorage": {
      "available": true,
      "reason": null
    }
  }
}
```

### saveDraft (refused)

Errors use the ordinary error shape. A stored password stays with the server and user it was entered for.

Request:

<!-- request: saveDraft (refused) -->

```json
{
  "kind": "saveDraft",
  "draft": {
    "connectionId": "con_example",
    "projectId": "prj_example",
    "baseRevision": 1,
    "name": "Billing replica",
    "environment": "production",
    "endpoint": {
      "kind": "postgres",
      "server": {
        "host": "other.test",
        "port": 5432,
        "database": "app",
        "schema": null,
        "user": "reader",
        "changeUser": null,
        "tls": {
          "kind": "verify",
          "caFile": null
        },
        "ssh": null
      }
    },
    "agentReads": "ask",
    "restrictedColumns": [
      {
        "table": "accounts",
        "column": "recovery_code"
      }
    ],
    "followsReplaced": false
  },
  "secrets": {
    "password": {
      "kind": "keep"
    },
    "changePassword": {
      "kind": "keep"
    },
    "sshPassphrase": {
      "kind": "keep"
    }
  },
  "acceptDatabase": null,
  "keepSecretsForSessionOnly": false,
  "createAccounts": false
}
```

Outcome:

<!-- outcome: saveDraft (refused) -->

```json
{
  "kind": "error",
  "error": {
    "code": "PASSWORD_NEEDED",
    "message": "Enter the password again. The stored one belongs to another server, user, route or TLS setting."
  }
}
```

### showConnection

The main window comes forward, and this connection becomes the current one of its project.

Request:

<!-- request: showConnection -->

```json
{
  "kind": "showConnection",
  "connectionId": "con_example"
}
```

Outcome:

<!-- outcome: showConnection -->

```json
{
  "kind": "ok",
  "response": {
    "kind": "showConnection",
    "connectionId": "con_example"
  }
}
```

### removeConnection

Needs a native confirmation, which the window cannot give.

Request:

<!-- request: removeConnection -->

```json
{
  "kind": "removeConnection",
  "connectionId": "con_example"
}
```

Outcome:

<!-- outcome: removeConnection -->

```json
{
  "kind": "ok",
  "response": {
    "kind": "removeConnection",
    "connectionId": "con_example"
  }
}
```

### addDatabases

One connection for each picked database. `server` groups them. `failed` names one that could not be saved after others were.

Request:

<!-- request: addDatabases -->

```json
{
  "kind": "addDatabases",
  "source": {
    "kind": "new",
    "draft": {
      "connectionId": null,
      "projectId": "prj_example",
      "baseRevision": null,
      "name": "Dumps",
      "environment": "production",
      "endpoint": {
        "kind": "postgres",
        "server": {
          "host": "db.test",
          "port": 5432,
          "database": "app",
          "schema": null,
          "user": "reader",
          "changeUser": null,
          "tls": {
            "kind": "verify",
            "caFile": null
          },
          "ssh": null
        }
      },
      "agentReads": "ask",
      "restrictedColumns": [
        {
          "table": "accounts",
          "column": "recovery_code"
        }
      ],
      "followsReplaced": false
    },
    "secrets": {
      "password": {
        "kind": "set",
        "value": "a-password-typed-in-the-window"
      },
      "changePassword": {
        "kind": "keep"
      },
      "sshPassphrase": {
        "kind": "keep"
      }
    },
    "keepSecretsForSessionOnly": false
  },
  "databases": ["crm_dump"],
  "listed": ["crm_dump", "shop_dump"]
}
```

Outcome:

<!-- outcome: addDatabases -->

```json
{
  "kind": "ok",
  "response": {
    "kind": "addDatabases",
    "added": [
      {
        "id": "con_picked",
        "projectId": "prj_example",
        "name": "crm_dump",
        "environment": "production",
        "dialect": "postgres",
        "revision": 1,
        "endpoint": "db.test:5432",
        "database": "crm_dump",
        "server": {
          "id": "srv_example",
          "name": "Dumps"
        },
        "missing": false,
        "newOnServer": 0,
        "permission": "readOnly",
        "agentReads": "ask",
        "userDefined": true,
        "status": {
          "kind": "disconnected"
        },
        "capabilities": {
          "introspection": {
            "kind": "disabled",
            "reason": "Connect to the database first."
          },
          "cancellation": {
            "kind": "disabled",
            "reason": "Connect to the database first."
          },
          "safeReads": {
            "kind": "disabled",
            "reason": "Connect to the database first."
          },
          "explain": {
            "kind": "disabled",
            "reason": "Connect to the database first."
          },
          "transactionalWrites": {
            "kind": "disabled",
            "reason": "Connect to the database first."
          },
          "recovery": {
            "kind": "disabled",
            "reason": "Connect to the database first."
          }
        }
      }
    ],
    "failed": null
  }
}
```

<!-- examples:end -->
