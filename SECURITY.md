# Security

Mirno is in early development. The only official builds are on the [releases page](https://github.com/Term164/mirno/releases) of this repository. Fixes go into the newest version. Mirno opens the databases you add, and it was only tested on disposable ones with made-up data. Read [what works and what does not](docs/capabilities.md) before you connect it to anything that matters, and have a backup of that database.

## Reporting a problem

Please report vulnerabilities privately through the repository's **Security → Report a vulnerability** page. Do not open a public issue. Include the version or commit, the platform and steps that use synthetic data. Never send real credentials or customer rows.

## What Mirno tries to guarantee

The guarantee covers operations that go through Mirno. An agent that has its own shell access and its own database credentials can act outside it.

The threat model, including what is not yet enforced, is in [`docs/threat-model.md`](docs/threat-model.md). The safest set-up is an account that can only read, see [accounts for Mirno](docs/accounts.md).
