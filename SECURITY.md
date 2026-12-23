# Security

Mirno is pre-release software. It currently opens synthetic sample databases only.

## Reporting a problem

Please report vulnerabilities privately through the repository's **Security → Report a vulnerability** page. Do not open a public issue. Include the version or commit, the platform and steps that use synthetic data. Never send real credentials or customer rows.

## What Mirno tries to guarantee

The guarantee covers operations that go through Mirno. An agent that has its own shell access and its own database credentials can act outside it.

The threat model, including what is not yet enforced, is in [`docs/threat-model.md`](docs/threat-model.md).
