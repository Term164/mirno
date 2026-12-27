import type {
  AccessRequest,
  Artifact,
  ChangePlan,
  Message,
  PairedClient,
  Proposal,
  Receipt,
  ThreadSummary,
} from "@mirno/contracts";
import {
  LUMEN,
  lumenConnections,
  lumenProjects,
  providers,
  signupDataset,
  SIGNUP_SQL,
  EMPTY,
} from "./lumen";
import { largeTables } from "./large";
import type { MemorySeed } from "./memory-transport";

export const FIXTURE_NAMES = [
  "investigation",
  "access-request",
  "program-request",
  "preview",
  "conflict",
  "receipt",
  "unknown-outcome",
  "disconnected",
  "empty-project",
  "fresh",
  "first-start",
  "large-database",
] as const;
export type FixtureName = (typeof FIXTURE_NAMES)[number];

export const FIXTURE_TITLES: Record<FixtureName, string> = {
  investigation: "Investigation: weekly signups with chart and SQL",
  "access-request": "An agent asks for access to Production",
  "program-request": "A paired program asks for access to Production",
  preview: "A change preview waiting for review",
  conflict: "A concurrent edit blocked a change",
  receipt: "A saved change that can be reverted",
  "unknown-outcome": "A commit whose outcome is unknown",
  disconnected: "Production is disconnected and results are stale",
  "empty-project": "A project with no connections",
  fresh: "A fresh window on the Lumen sample",
  "first-start": "Mirno opens for the first time",
  "large-database": "A database with some hundred tables",
};

export interface FixtureOpen {
  threadId?: string;
  artifactId?: string;
  proposalId?: string;
}

export interface Fixture {
  seed: MemorySeed;
  open: FixtureOpen;
}

const minutes = (n: number) => new Date(Date.now() - n * 60_000).toISOString();
const hours = (n: number) => minutes(n * 60);
const days = (n: number) => hours(n * 24);

function pairedProgram(): PairedClient {
  return {
    id: "cli_seed",
    projectId: LUMEN,
    name: "T3 Code",
    createdAt: days(2),
    sessions: 1,
    start: {
      program: "/Applications/Mirno.app/Contents/MacOS/mirno-mcp",
      arguments: [
        "--pairing",
        "/Users/sample/Library/Application Support/Mirno/link/clients/cli_seed.json",
      ],
    },
  };
}

function threads(): ThreadSummary[] {
  return [
    {
      id: "thr_signups",
      projectId: LUMEN,
      title: "Weekly signups",
      pinned: true,
      updatedAt: minutes(12),
    },
    {
      id: "thr_test",
      projectId: LUMEN,
      title: "Review test accounts",
      pinned: false,
      updatedAt: hours(3),
    },
    {
      id: "thr_slow",
      projectId: LUMEN,
      title: "Slow sign-in query",
      pinned: false,
      updatedAt: days(1),
    },
    {
      id: "thr_schemas",
      projectId: LUMEN,
      title: "Compare schemas",
      pinned: false,
      updatedAt: days(4),
    },
    {
      id: "thr_old",
      projectId: LUMEN,
      title: "Import log questions",
      pinned: false,
      updatedAt: days(20),
    },
  ];
}

const production = lumenConnections().find((c) => c.id === "con_lumen_production")!;
const productionTarget = {
  projectId: LUMEN,
  connectionId: production.id,
  revision: production.revision,
  database: production.database,
};

function signupArtifact(resultId: string, resultAvailable = true): Artifact {
  const data = signupDataset(production.id);
  return {
    id: "art_signups",
    threadId: "thr_signups",
    title: "Weekly signups",
    target: productionTarget,
    copiedFrom: null,
    draftSql: SIGNUP_SQL,
    draftParams: [],
    updatedAt: minutes(12),
    versions: [
      {
        version: 1,
        sql: SIGNUP_SQL,
        params: [],
        chart: {
          chart: "bar",
          xColumnId: "country",
          yColumnId: "gain",
          title: "Signup gain by country",
          measure: "Absolute change in signups, two complete weeks in UTC",
        },
        note: "07–13 Dec vs 14–20 Dec 2026, UTC",
        messageId: "msg_agent_signups",
        author: "Codex",
        createdAt: minutes(12),
        result: {
          resultId,
          target: productionTarget,
          columns: data.columns,
          rows: data.rows.length,
          pages: 1,
          elapsedMs: 24,
          truncated: null,
          executedAt: minutes(12),
        },
        resultAvailable,
      },
    ],
  };
}

const userQuestion = (id = "msg_user_signups"): Message => ({
  id,
  threadId: "thr_signups",
  role: "user",
  providerId: null,
  author: null,
  target: productionTarget,
  parts: [{ kind: "text", text: "Which country gained the most signups last week?" }],
  createdAt: minutes(13),
});

const agentAnswer = (): Message => ({
  id: "msg_agent_signups",
  threadId: "thr_signups",
  role: "agent",
  providerId: "codex",
  author: "Codex",
  target: productionTarget,
  createdAt: minutes(12),
  parts: [
    {
      kind: "tool",
      activity: {
        callId: "c1",
        tool: "describe_table",
        summary: "Read 1 view",
        detail: "core.signup_comparison",
        state: "succeeded",
      },
    },
    {
      kind: "tool",
      activity: {
        callId: "c2",
        tool: "run_read_query",
        summary: "Ran 1 query",
        detail: SIGNUP_SQL,
        state: "succeeded",
      },
    },
    { kind: "artifact", artifactId: "art_signups", version: 1, title: "Weekly signups" },
    { kind: "text", text: "Slovenia gained 19 signups, from 48 to 67. " },
    {
      kind: "text",
      text: "I compared the last two complete weeks in UTC by absolute change, without deleted or test accounts.",
    },
  ],
});

function base(): MemorySeed {
  return {
    projects: lumenProjects(),
    connections: lumenConnections(),
    providers: providers(),
    threads: threads(),
    messages: {},
    artifacts: [],
    saved: [
      {
        id: "sav_1",
        title: "Active test accounts",
        sql: "SELECT id, email FROM core.accounts WHERE is_test = 1 AND status = 'active';",
        target: { ...productionTarget, connectionId: "con_lumen_local", revision: 1 },
        updatedAt: days(2),
      },
    ],
    grants: [],
    proposals: [],
    receipts: [],
  };
}

const sampleGrant = (revoked = false) => ({
  id: "grt_seed",
  actor: { kind: "agent" as const, providerId: "codex", threadId: "thr_signups" },
  projectId: LUMEN,
  connectionId: "con_lumen_production",
  revision: 3,
  actions: ["readMetadata" as const, "runQuery" as const],
  tables: [{ schema: "core", name: "signup_comparison" }],
  deniedColumns: ["recovery_code"],
  createdAt: minutes(14),
  expiresAt: new Date(Date.now() + 46 * 60_000).toISOString(),
  revokedAt: revoked ? minutes(1) : null,
});

function changePlan(): ChangePlan {
  const row = (id: number) => ({
    key: [{ column: "id", value: { t: "int" as const, v: String(id) } }],
    before: [
      { column: "status", value: { t: "text" as const, v: "active", truncated: false, bytes: 6 } },
    ],
    after: [
      {
        column: "status",
        value: { t: "text" as const, v: "inactive", truncated: false, bytes: 8 },
      },
    ],
    alsoChanged: [],
  });
  return {
    action: "update",
    filledIn: [],
    table: { schema: "core", name: "accounts" },
    keyColumns: ["id"],
    changedColumns: ["status"],
    rows: [row(104), row(118), row(203)],
    sql: "UPDATE core.accounts SET status = ? WHERE id = ?",
    warnings: [],
  };
}

function proposal(state: Proposal["state"], id = "prp_accounts"): Proposal {
  return {
    id,
    threadId: "thr_test",
    actor: { kind: "agent", providerId: "codex", threadId: "thr_test" },
    target: productionTarget,
    title: "Deactivate 3 test accounts",
    intent: "Set status to inactive for the active test accounts 104, 118 and 203.",
    proposedSql: "UPDATE core.accounts SET status = 'inactive' WHERE id IN (104, 118, 203);",
    reverts: null,
    testOf: null,
    state,
    createdAt: minutes(5),
  };
}

function receipt(id: string, over: Pick<Receipt, "state"> & Partial<Receipt>): Receipt {
  return {
    action: "update",
    id,
    proposalId: "prp_accounts",
    target: productionTarget,
    title: "Deactivate 3 test accounts",
    rows: 3,
    committedAt: null,
    recovery: { kind: "revert", retentionDays: 7 },
    recoveryExpiresAt: new Date(Date.now() + 7 * 24 * 60 * 60_000).toISOString(),
    reverts: null,
    revertedBy: null,
    evidence: null,
    ...over,
  };
}

export function fixture(name: FixtureName): Fixture {
  const seed = base();
  switch (name) {
    case "fresh":
      return { seed, open: {} };
    case "large-database":
      return { seed: { ...seed, tables: largeTables() }, open: {} };
    case "investigation": {
      seed.artifacts = [signupArtifact("res_seed_1")];
      seed.messages = { thr_signups: [userQuestion(), agentAnswer()] };
      seed.results = { res_seed_1: [signupDataset(production.id).rows] };
      seed.grants = [sampleGrant()];
      return { seed, open: { threadId: "thr_signups", artifactId: "art_signups" } };
    }
    case "program-request": {
      const client = pairedProgram();
      seed.clients = [client];
      seed.accessRequests = [
        {
          id: "acc_program",
          actor: {
            kind: "externalClient",
            clientId: client.id,
            sessionId: "cse_seed",
            name: client.name,
          },
          target: productionTarget,
          actions: ["readMetadata", "runQuery", "shareWithProvider", "showInHost"],
          tables: [{ schema: "core", name: "signup_comparison" }],
          reason: "To compare signups by country for the last two complete weeks.",
          providerName: client.name,
          leavesDevice: true,
        },
      ];
      return { seed, open: {} };
    }
    case "access-request": {
      const request: AccessRequest = {
        id: "acc_seed",
        actor: { kind: "agent", providerId: "codex", threadId: "thr_signups" },
        target: productionTarget,
        actions: ["readMetadata", "runQuery"],
        tables: [{ schema: "core", name: "signup_comparison" }],
        reason: "To compare signups by country for the last two complete weeks.",
        providerName: "Codex",
        leavesDevice: true,
      };
      seed.messages = {
        thr_signups: [
          userQuestion(),
          {
            id: "msg_agent_signups",
            threadId: "thr_signups",
            role: "agent",
            providerId: "codex",
            author: "Codex",
            target: productionTarget,
            createdAt: minutes(1),
            parts: [{ kind: "access", request, decision: "pending" }],
          },
        ],
      };
      return { seed, open: { threadId: "thr_signups" } };
    }
    case "preview": {
      seed.proposals = [
        proposal({
          kind: "previewed",
          previewId: "prv_accounts",
          plan: changePlan(),
          recovery: { kind: "revert", retentionDays: 7 },
          server: "SQLite 3.46",
          previewedAt: minutes(1),
          expiresAt: new Date(Date.now() + 272_000).toISOString(),
        }),
      ];
      return { seed, open: { threadId: "thr_test", proposalId: "prp_accounts" } };
    }
    case "conflict": {
      seed.proposals = [
        proposal({
          kind: "conflict",
          summary: "Row 118 of accounts changed since the review. No rows were updated.",
          rows: [
            {
              key: [{ column: "id", value: { t: "int", v: "118" } }],
              before: [
                { column: "status", value: { t: "text", v: "active", truncated: false, bytes: 6 } },
              ],
              after: [
                {
                  column: "status",
                  value: { t: "text", v: "locked", truncated: false, bytes: 6 },
                },
              ],
              alsoChanged: [],
            },
          ],
        }),
      ];
      return { seed, open: { proposalId: "prp_accounts" } };
    }
    case "receipt": {
      seed.proposals = [proposal({ kind: "committed", receiptId: "rcp_saved" })];
      seed.receipts = [receipt("rcp_saved", { state: "committed", committedAt: minutes(2) })];
      return { seed, open: { proposalId: "prp_accounts" } };
    }
    case "unknown-outcome": {
      seed.proposals = [proposal({ kind: "outcomeUnknown", receiptId: "rcp_unknown" })];
      seed.receipts = [receipt("rcp_unknown", { state: "unknown" })];
      return { seed, open: { proposalId: "prp_accounts" } };
    }
    case "disconnected": {
      seed.artifacts = [signupArtifact("res_seed_1", false)];
      seed.messages = { thr_signups: [userQuestion(), agentAnswer()] };
      seed.connections = seed.connections.map((c) =>
        c.id === "con_lumen_production" ? { ...c, status: { kind: "disconnected" as const } } : c,
      );
      return { seed, open: { threadId: "thr_signups", artifactId: "art_signups" } };
    }
    case "first-start": {
      seed.projects = [];
      seed.connections = [];
      seed.threads = [];
      seed.saved = [];
      return { seed, open: {} };
    }
    case "empty-project": {
      seed.projects = [
        { id: EMPTY, name: "Untitled project", defaultConnectionId: null, sampleData: false },
      ];
      seed.connections = [];
      seed.threads = [];
      seed.saved = [];
      return { seed, open: {} };
    }
  }
}
