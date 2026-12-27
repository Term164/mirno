import {
  defaults,
  type ChartSpec,
  type LinkSide,
  type NewValue,
  type QueryParam,
  type Request,
  type RequestKind,
  type Response,
  type ServiceEvent,
  type Subject,
} from "@mirno/contracts";

/** The agent that answers on both sides. */
export const SIMULATOR_ID = "simulator";

/** A view to look at, and the large table that the service has on another sample connection. */
const ONLY_IN_MEMORY = new Set(["signup_comparison", "activity_samples"]);

/** What a run remembers from earlier answers, so later requests can name what was made. */
export interface Context {
  side: "memory" | "service";
  ids: Record<string, string>;
}

export interface Step {
  name: string;
  request(context: Context): Request;
  capture?(response: Response, context: Context, events: readonly ServiceEvent[]): void;
  /** Wait for events the request starts, such as the batches of a query. */
  settleMs?: number;
  /** Also compare which events the request caused. */
  compareEvents?: boolean;
  /** The part of the response whose value, not only its shape, both services must agree on. */
  exact?(response: Response): unknown;
}

/**
 * How each kind of request is checked. A new kind fails the type check until it has a step or a
 * reason it cannot have one. The coverage test keeps this list and `STEPS` in line.
 */
export const COVERAGE: Record<RequestKind, "step" | { exempt: string }> = {
  bootstrap: "step",
  connect: "step",
  disconnect: "step",
  setDefaultConnection: "step",
  getCatalog: "step",
  getDefinition: "step",
  getAreaNames: "step",
  nameAreas: "step",
  listThreads: "step",
  createThread: "step",
  getThread: "step",
  updateThread: "step",
  deleteThread: "step",
  listArtifacts: "step",
  getArtifact: "step",
  openArtifact: "step",
  createArtifact: "step",
  updateDraft: "step",
  setChart: "step",
  copyArtifact: "step",
  closeArtifact: "step",
  analyzeSql: "step",
  runArtifact: "step",
  cancelQuery: "step",
  acknowledgeBatch: "step",
  getPage: "step",
  getCellValue: "step",
  saveResult: "step",
  explainArtifact: "step",
  listSavedQueries: "step",
  saveQuery: "step",
  deleteSavedQuery: "step",
  listProviders: "step",
  chooseProgram: "step",
  forgetProgram: "step",
  sendPrompt: "step",
  draftSummary: "step",
  stopTurn: "step",
  resolveAccess: "step",
  listGrants: "step",
  revokeGrant: "step",
  listClients: "step",
  pairClient: "step",
  removeClient: "step",
  listProposals: "step",
  getProposal: "step",
  discardProposal: "step",
  copyProposal: "step",
  testOnDump: "step",
  openReview: "step",
  listReceipts: "step",
  draftChange: "step",
  getEditing: "step",
  followRow: "step",
  draftEdits: "step",
  draftNewRow: "step",
  draftDeletion: "step",
  revertReceipt: "step",
  checkOutcome: "step",
  settleOutcome: "step",
  forgetRecovery: "step",
  addSample: "step",
  checkForUpdate: {
    exempt: "The real service asks the page of the releases from the app, which the bridge cannot.",
  },
  getProblemReport: "step",
  openHelp: {
    exempt: "The real service opens a page or a folder, which the bridge has no screen for.",
  },
  openSetup: {
    exempt:
      "The real service opens a window of the desktop app, which the bridge has no screen for.",
  },
};

const PROJECT = "prj_lumen";
const LOCAL = "con_lumen_local";
const SANDBOX = "con_lumen_sandbox";
const DUMP = "con_lumen_dump";
const PRODUCTION = "con_lumen_production";
const MISSING = "missing_thing";
const SELECT = "SELECT 1 AS one";
const SLOW_ENOUGH = 400;
const SETTLE_MS = 50;

const ACCOUNTS = "SELECT * FROM accounts ORDER BY id";
const EVENTS = "SELECT * FROM events ORDER BY id";

/** Edited cells by row and column. Both services have to write, or refuse, them the same way. */
const statement = (sql: string, params: QueryParam[] = []): Subject => ({
  kind: "statement",
  sql,
  params,
  problem: null,
});
/** A statement with one parameter. */
const bound = (label: string, v: string): Subject =>
  statement("select id from accounts where status = ?", [
    { label, type: "text", value: { t: "text", v, truncated: false, bytes: v.length } },
  ]);

const EDITS: { name: string; cells: [row: number, column: string, value: string | null][] }[] = [
  { name: "edit one cell", cells: [[0, "status", "it's off"]] },
  { name: "set a cell to NULL", cells: [[1, "display_name", null]] },
  {
    name: "edit two cells of one row",
    cells: [
      [0, "status", "inactive"],
      [0, "display_name", "A"],
    ],
  },
  {
    name: "give rows the same value",
    cells: [
      [2, "status", "inactive"],
      [0, "status", "inactive"],
    ],
  },
  {
    name: "give rows different values",
    cells: [
      [0, "status", "inactive"],
      [1, "display_name", "B"],
      [2, "display_name", "C"],
    ],
  },
  { name: "edit no cell", cells: [] },
  { name: "edit a key", cells: [[0, "id", "7"]] },
  { name: "edit a restricted cell", cells: [[0, "recovery_code", "x"]] },
  { name: "set a cell to NULL that takes none", cells: [[3, "status", null]] },
  { name: "edit a column that is not shown", cells: [[0, "nothing", "x"]] },
  { name: "edit a row that is not there", cells: [[1_000_000, "status", "x"]] },
  {
    name: "edit a cell twice",
    cells: [
      [0, "status", "a"],
      [0, "status", "b"],
    ],
  },
  {
    name: "edit too many rows",
    cells: Array.from({ length: defaults.changes.rowsMax + 1 }, (_, row) => [row, "status", "x"]),
  },
];

/** The rows of both samples have other keys, so each key is named by when it first appears. */
function withoutKeys(sql: string): string {
  const seen: string[] = [];
  return sql.replace(/\b\d+\b/g, (key) => {
    if (!seen.includes(key)) seen.push(key);
    return `#${seen.indexOf(key)}`;
  });
}

/** Rows for the table events. Both services have to write, or refuse, them the same way. */
const NEW_ROWS: { name: string; values: NewValue[] }[] = [
  {
    name: "add a row",
    values: [
      { column: "account_id", value: " 1 " },
      { column: "kind", value: "it's new" },
      { column: "occurred_at", value: "2026-12-22T09:00:00Z" },
      { column: "payload", value: "{}" },
    ],
  },
  { name: "add a row without a value", values: [] },
  { name: "add a row that lacks values", values: [{ column: "kind", value: "x" }] },
  {
    name: "add a row that lacks one value",
    values: ["account_id", "kind", "occurred_at"].map((column) => ({ column, value: "1" })),
  },
  { name: "add a row with a NULL that is not taken", values: [{ column: "kind", value: null }] },
  { name: "add a row with a text for a number", values: [{ column: "account_id", value: "one" }] },
  { name: "add a row with nothing for a number", values: [{ column: "account_id", value: "" }] },
  { name: "add a row with an unknown column", values: [{ column: "nothing", value: "x" }] },
  {
    name: "add a row with a column twice",
    values: [
      { column: "kind", value: "a" },
      { column: "kind", value: "b" },
    ],
  },
];
const DELETIONS: { name: string; rows: number[] }[] = [
  { name: "delete a row", rows: [0] },
  { name: "delete rows", rows: [2, 0, 2] },
  { name: "delete no row", rows: [] },
  { name: "delete a row that is not there", rows: [1_000_000] },
  {
    name: "delete too many rows",
    rows: Array.from({ length: defaults.changes.rowsMax + 1 }, (_, row) => row),
  },
];

/** What a drafted change says, without the keys of the rows, which differ between the samples. */
const wording = (r: Response): unknown =>
  "proposal" in r
    ? [r.proposal.title, r.proposal.intent, withoutKeys(r.proposal.proposedSql)]
    : null;

function chartOf(column: string): ChartSpec {
  return {
    chart: "bar",
    xColumnId: column,
    yColumnId: column,
    title: "Ones",
    measure: "Count of ones",
  };
}

function id(context: Context, name: string): string {
  const value = context.ids[name];
  if (value === undefined) throw new Error(`${name} was not captured before it was needed`);
  return value;
}

function keep(name: string, pick: (response: Response) => string | undefined) {
  return (response: Response, context: Context): void => {
    const value = pick(response);
    if (value !== undefined) context.ids[name] = value;
  };
}

/** Rows to go to from the first event. Its account is another one in each sample. */
const FOLLOWED: { name: string; row: number; to: [LinkSide, string, string, string] | null }[] = [
  { name: "read a row as a whole", row: 0, to: null },
  { name: "read a row that is not there", row: 1_000_000, to: null },
  {
    name: "read the row that a row belongs to",
    row: 0,
    to: ["belongsTo", "events", "account_id", "accounts"],
  },
  {
    name: "follow a foreign key that is not there",
    row: 0,
    to: ["belongsTo", "events", "kind", "accounts"],
  },
  {
    name: "follow a foreign key of another table",
    row: 0,
    to: ["pointsHere", "events", "account_id", "accounts"],
  },
];

const linkOf = (
  context: Context,
  [side, table, column, other]: [LinkSide, string, string, string],
) => {
  const schema = id(context, "schema");
  return {
    side,
    table: { schema, name: table },
    columns: [column],
    pointsAt: { schema, name: other },
  };
};

/** What was read, without the values, which differ between the samples. */
const foundOf = (r: Response): unknown =>
  r.kind === "followRow"
    ? [
        r.found.table.name,
        r.found.columns.map(({ name }) => name),
        r.found.sql.replace(/\d+/g, "1"),
        r.found.more,
      ]
    : r;

/** Questions about something on screen that may not go to an agent. */
const aboutRefused: [name: string, about: Subject][] = [
  ["ask about SQL that names a restricted column", statement("select recovery_code from accounts")],
  ["ask about SQL with a restricted name in a label", bound("recovery_code", "active")],
  ["ask about SQL with a restricted name in a value", bound("status", "recovery_code")],
  [
    "ask about SQL with a value that is too long",
    bound("status", "x".repeat(defaults.limits.attachedSqlMaxChars)),
  ],
  ["ask about no SQL", statement(" ")],
  [
    "ask about SQL that is too long",
    statement("x".repeat(defaults.limits.attachedSqlMaxChars + 1)),
  ],
  ["ask about an unknown table", { kind: "table", table: { schema: "", name: MISSING } }],
  ["ask about no areas", { kind: "areas", areas: [] }],
  ["ask about an area without tables", { kind: "areas", areas: [[]] }],
  [
    "ask about an area with an unknown table",
    { kind: "areas", areas: [[{ schema: "", name: MISSING }]] },
  ],
  ["ask about an unknown change", { kind: "change", proposalId: MISSING }],
];

/** Asks about something on screen in the thread that was asked in. */
const askAbout = (name: string, about: Subject): Step => ({
  name,
  request: (c) => ({
    kind: "sendPrompt",
    threadId: id(c, "asked"),
    connectionId: LOCAL,
    providerId: SIMULATOR_ID,
    model: null,
    effort: null,
    text: "look",
    summary: null,
    attachments: [],
    about,
  }),
});

const nameArea = (name: string): Request => ({
  kind: "nameAreas",
  connectionId: LOCAL,
  names: [{ table: { schema: "main", name: "accounts" }, name }],
});

export const STEPS: Step[] = [
  {
    name: "bootstrap",
    request: () => ({ kind: "bootstrap" }),
    exact: (r) =>
      r.kind === "bootstrap"
        ? r.connections.map((c) => `${c.environment}: ${c.permission}`).sort()
        : null,
  },
  { name: "connect", request: () => ({ kind: "connect", connectionId: LOCAL }) },
  {
    name: "connect a second connection",
    request: () => ({ kind: "connect", connectionId: SANDBOX }),
  },
  {
    name: "set the default connection",
    request: () => ({ kind: "setDefaultConnection", projectId: PROJECT, connectionId: SANDBOX }),
  },
  {
    name: "read the catalog",
    request: () => ({ kind: "getCatalog", connectionId: LOCAL, refresh: false }),
    capture: keep("schema", (r) =>
      r.kind === "getCatalog"
        ? r.catalog.tables.find((table) => table.name === "accounts")?.schema
        : undefined,
    ),
    exact: (r) =>
      r.kind === "getCatalog"
        ? r.catalog.tables
            .filter((table) => !ONLY_IN_MEMORY.has(table.name))
            .map(({ name, columns }) => [name, columns.map((c) => c.name)] as const)
            .sort(([a], [b]) => a.localeCompare(b))
        : r,
  },
  {
    name: "refresh the catalog",
    request: () => ({ kind: "getCatalog", connectionId: LOCAL, refresh: true }),
  },
  {
    name: "read the code of a trigger",
    request: () => ({
      kind: "getDefinition",
      connectionId: LOCAL,
      object: {
        kind: "trigger",
        schema: "main",
        table: "audited_settings",
        name: "audited_settings_changed",
      },
    }),
    exact: (r) => (r.kind === "getDefinition" ? r.definition : undefined),
  },
  {
    name: "read the code of a view that does not exist",
    request: () => ({
      kind: "getDefinition",
      connectionId: LOCAL,
      object: { kind: "view", schema: "main", name: "missing_view" },
    }),
    exact: (r) => (r.kind === "getDefinition" ? r.definition : undefined),
  },
  {
    name: "name an area",
    request: () => nameArea(" People "),
    exact: (r) => (r.kind === "nameAreas" ? r.names : undefined),
  },
  { name: "give an area a name that is too long", request: () => nameArea("x".repeat(500)) },
  {
    name: "read the names of areas",
    request: () => ({ kind: "getAreaNames", connectionId: LOCAL }),
    exact: (r) => (r.kind === "getAreaNames" ? r.names : undefined),
  },
  {
    name: "take the name of an area away",
    request: () => nameArea(""),
    exact: (r) => (r.kind === "nameAreas" ? r.names : undefined),
  },
  {
    name: "list threads",
    request: () => ({ kind: "listThreads", projectId: PROJECT, search: null }),
  },
  {
    name: "create a thread",
    request: () => ({ kind: "createThread", projectId: PROJECT, title: "Parity thread" }),
    capture: keep("thread", (r) => (r.kind === "createThread" ? r.thread.id : undefined)),
  },
  { name: "read a thread", request: (c) => ({ kind: "getThread", threadId: id(c, "thread") }) },
  {
    name: "rename and pin a thread",
    request: (c) => ({
      kind: "updateThread",
      threadId: id(c, "thread"),
      title: "Renamed",
      pinned: true,
    }),
    exact: (r) => (r.kind === "updateThread" ? [r.thread.title, r.thread.pinned] : null),
  },
  {
    name: "search threads",
    request: () => ({ kind: "listThreads", projectId: PROJECT, search: "Renamed" }),
  },
  {
    name: "analyze SQL",
    request: () => ({ kind: "analyzeSql", dialect: "sqlite", sql: `${SELECT}; DELETE FROM t` }),
    exact: (r) => (r.kind === "analyzeSql" ? r.statements : null),
  },
  {
    name: "create an artifact",
    request: (c) => ({
      kind: "createArtifact",
      connectionId: LOCAL,
      threadId: id(c, "thread"),
      title: "Parity query",
      sql: SELECT,
      params: [],
    }),
    capture: keep("artifact", (r) => (r.kind === "createArtifact" ? r.artifact.id : undefined)),
  },
  {
    name: "read an artifact",
    request: (c) => ({ kind: "getArtifact", artifactId: id(c, "artifact") }),
  },
  {
    name: "update a draft",
    request: (c) => ({
      kind: "updateDraft",
      artifactId: id(c, "artifact"),
      title: "Parity query 2",
      sql: "SELECT 2 AS one",
      params: [],
    }),
  },
  {
    name: "run an artifact",
    request: (c) => ({
      kind: "runArtifact",
      artifactId: id(c, "artifact"),
      sql: SELECT,
      params: [],
    }),
    capture: (response, context, events) => {
      if (response.kind === "runArtifact") context.ids["query"] = response.queryId;
      for (const event of events) {
        if (event.kind !== "query") continue;
        if (event.event.kind === "started") {
          context.ids["result"] = event.event.resultId;
          const column = event.event.columns[0];
          if (column) context.ids["column"] = column.id;
        }
        if (event.event.kind === "batch") context.ids["sequence"] = String(event.event.sequence);
      }
    },
    settleMs: SLOW_ENOUGH,
    compareEvents: true,
  },
  {
    name: "read a result page",
    request: (c) => ({
      kind: "getPage",
      resultId: id(c, "result"),
      sequence: Number(c.ids["sequence"] ?? 0),
    }),
  },
  {
    name: "read a value in full that is not cut off",
    request: (c) => ({
      kind: "getCellValue",
      resultId: id(c, "result"),
      row: 0,
      columnId: id(c, "column"),
    }),
  },
  {
    name: "save a result as a file",
    request: (c) => ({ kind: "saveResult", resultId: id(c, "result"), format: "csv" }),
    exact: (r) => (r.kind === "saveResult" ? r.saved : r),
  },
  {
    name: "acknowledge a batch",
    request: (c) => ({
      kind: "acknowledgeBatch",
      queryId: id(c, "query"),
      sequence: Number(c.ids["sequence"] ?? 0),
    }),
  },
  {
    name: "create a query of one table",
    request: () => ({
      kind: "createArtifact",
      connectionId: LOCAL,
      threadId: null,
      title: "Accounts",
      sql: ACCOUNTS,
      params: [],
    }),
    capture: keep("accounts", (r) => (r.kind === "createArtifact" ? r.artifact.id : undefined)),
  },
  {
    name: "run a query of one table",
    request: (c) => ({
      kind: "runArtifact",
      artifactId: id(c, "accounts"),
      sql: ACCOUNTS,
      params: [],
    }),
    capture: (_response, context, events) => {
      for (const event of events) {
        if (event.kind !== "query" || event.event.kind !== "started") continue;
        context.ids["accountRows"] = event.event.resultId;
        for (const column of event.event.columns) context.ids[`of ${column.name}`] = column.id;
      }
    },
    settleMs: SLOW_ENOUGH,
  },
  {
    name: "ask which cells of a table can be edited",
    request: (c) => ({ kind: "getEditing", resultId: id(c, "accountRows") }),
    exact: (r) =>
      r.kind === "getEditing" && r.editing.kind === "editable"
        ? [
            r.editing.table.name,
            r.editing.columns.map((column) => [column.nullable, column.readOnly, column.choices]),
            r.editing.rows,
            r.rowsOf?.name,
          ]
        : r,
  },
  ...EDITS.map(({ name, cells }): Step => ({
    name,
    request: (c) => ({
      kind: "draftEdits",
      resultId: id(c, "accountRows"),
      edits: cells.map(([row, column, value]) => ({
        row,
        columnId: c.ids[`of ${column}`] ?? column,
        value,
      })),
    }),
    exact: wording,
  })),
  {
    name: "create a query of a table whose rows can go",
    request: () => ({
      kind: "createArtifact",
      connectionId: LOCAL,
      threadId: null,
      title: "Events",
      sql: EVENTS,
      params: [],
    }),
    capture: keep("events", (r) => (r.kind === "createArtifact" ? r.artifact.id : undefined)),
  },
  {
    name: "run a query of a table whose rows can go",
    request: (c) => ({
      kind: "runArtifact",
      artifactId: id(c, "events"),
      sql: EVENTS,
      params: [],
    }),
    capture: (_response, context, events) => {
      for (const event of events)
        if (event.kind === "query" && event.event.kind === "started")
          context.ids["eventRows"] = event.event.resultId;
    },
    settleMs: SLOW_ENOUGH,
  },
  {
    name: "ask what a new row of a table can have",
    request: (c) => ({ kind: "getEditing", resultId: id(c, "eventRows") }),
    exact: (r) => (r.kind === "getEditing" && r.editing.kind === "editable" ? r.editing.rows : r),
  },
  ...FOLLOWED.map(({ name, row, to }): Step => ({
    name,
    request: (c) => ({
      kind: "followRow",
      resultId: id(c, "eventRows"),
      row,
      link: to && linkOf(c, to),
    }),
    capture: keep(name, (r) => (r.kind === "followRow" ? r.found.resultId : undefined)),
    exact: foundOf,
  })),
  {
    name: "read the rows that belong to a row",
    request: (c) => ({
      kind: "followRow",
      resultId: id(c, "read the row that a row belongs to"),
      row: 0,
      link: linkOf(c, ["pointsHere", "events", "account_id", "accounts"]),
    }),
    exact: (r) => (r.kind === "followRow" ? r.found.sql.replace(/\d+/g, "1") : r),
  },
  ...NEW_ROWS.map(({ name, values }): Step => ({
    name,
    request: (c) => ({ kind: "draftNewRow", resultId: id(c, "eventRows"), values }),
    exact: wording,
  })),
  ...DELETIONS.map(({ name, rows }): Step => ({
    name,
    request: (c) => ({ kind: "draftDeletion", resultId: id(c, "eventRows"), rows }),
    exact: wording,
  })),
  {
    name: "add a row to a table with a restricted column",
    request: (c) => ({ kind: "draftNewRow", resultId: id(c, "accountRows"), values: [] }),
  },
  {
    name: "delete a row of a table with a restricted column",
    request: (c) => ({ kind: "draftDeletion", resultId: id(c, "accountRows"), rows: [0] }),
  },
  {
    name: "set a chart",
    request: (c) => ({
      kind: "setChart",
      artifactId: id(c, "artifact"),
      version: 1,
      chart: chartOf(id(c, "column")),
    }),
  },
  {
    name: "clear a chart",
    request: (c) => ({ kind: "setChart", artifactId: id(c, "artifact"), version: 1, chart: null }),
  },
  {
    name: "explain an artifact",
    request: (c) => ({
      kind: "explainArtifact",
      artifactId: id(c, "artifact"),
      sql: SELECT,
      params: [],
    }),
  },
  {
    name: "copy an artifact",
    request: (c) => ({
      kind: "copyArtifact",
      artifactId: id(c, "artifact"),
      connectionId: SANDBOX,
    }),
    capture: keep("copy", (r) => (r.kind === "copyArtifact" ? r.artifact.id : undefined)),
  },
  { name: "list artifacts", request: () => ({ kind: "listArtifacts", projectId: PROJECT }) },
  {
    name: "save a query",
    request: (c) => ({ kind: "saveQuery", artifactId: id(c, "artifact"), title: "Parity saved" }),
    capture: keep("saved", (r) => (r.kind === "saveQuery" ? r.savedQuery.id : undefined)),
  },
  { name: "list saved queries", request: () => ({ kind: "listSavedQueries", projectId: PROJECT }) },
  {
    name: "delete a saved query",
    request: (c) => ({ kind: "deleteSavedQuery", savedQueryId: id(c, "saved") }),
  },
  {
    name: "close an artifact",
    request: (c) => ({ kind: "closeArtifact", artifactId: id(c, "copy") }),
  },
  {
    name: "run a closed artifact",
    request: (c) => ({
      kind: "runArtifact",
      artifactId: id(c, "copy"),
      sql: SELECT,
      params: [],
    }),
    exact: (r) => r,
  },
  {
    name: "list artifacts without the closed one",
    request: () => ({ kind: "listArtifacts", projectId: PROJECT }),
    exact: (r) => (r.kind === "listArtifacts" ? r.artifacts.length : null),
  },
  {
    name: "open a closed artifact",
    request: (c) => ({ kind: "openArtifact", artifactId: id(c, "copy") }),
  },
  {
    name: "list artifacts with the one that was opened again",
    request: () => ({ kind: "listArtifacts", projectId: PROJECT }),
    exact: (r) => (r.kind === "listArtifacts" ? r.artifacts.length : null),
  },
  { name: "list providers", request: () => ({ kind: "listProviders", refresh: false }) },
  { name: "list grants", request: () => ({ kind: "listGrants", projectId: PROJECT }) },
  { name: "list proposals", request: () => ({ kind: "listProposals", projectId: PROJECT }) },
  { name: "list receipts", request: () => ({ kind: "listReceipts", projectId: PROJECT }) },
  {
    name: "run a statement that changes data",
    request: (c) => ({
      kind: "runArtifact",
      artifactId: id(c, "artifact"),
      sql: "DELETE FROM accounts",
      params: [],
    }),
    settleMs: SLOW_ENOUGH,
    compareEvents: true,
  },
  {
    name: "run two statements",
    request: (c) => ({
      kind: "runArtifact",
      artifactId: id(c, "artifact"),
      sql: "SELECT 1; SELECT 2",
      params: [],
    }),
    settleMs: SLOW_ENOUGH,
    compareEvents: true,
  },
  {
    name: "run nothing",
    request: (c) => ({ kind: "runArtifact", artifactId: id(c, "artifact"), sql: "", params: [] }),
    settleMs: SLOW_ENOUGH,
    compareEvents: true,
  },
  {
    name: "run on a table that does not exist",
    request: (c) => ({
      kind: "runArtifact",
      artifactId: id(c, "artifact"),
      sql: "SELECT * FROM nothing_here",
      params: [],
    }),
    settleMs: SLOW_ENOUGH,
    compareEvents: true,
  },
  {
    name: "run with a parameter that has no value",
    request: (c) => ({
      kind: "runArtifact",
      artifactId: id(c, "artifact"),
      sql: "SELECT ? AS value",
      params: [{ label: "value", type: "int", value: null }],
    }),
    settleMs: SLOW_ENOUGH,
    compareEvents: true,
  },
  {
    name: "create a thread to ask in",
    request: () => ({ kind: "createThread", projectId: PROJECT, title: null }),
    capture: keep("asked", (r) => (r.kind === "createThread" ? r.thread.id : undefined)),
  },
  {
    name: "send a prompt",
    request: (c) => ({
      kind: "sendPrompt",
      threadId: id(c, "asked"),
      connectionId: LOCAL,
      providerId: SIMULATOR_ID,
      model: null,
      effort: null,
      text: "How many accounts are there?",
      summary: null,
      attachments: [],
    }),
    settleMs: SLOW_ENOUGH,
  },
  {
    name: "read the thread that was asked in",
    request: (c) => ({ kind: "getThread", threadId: id(c, "asked") }),
    exact: (r) => (r.kind === "getThread" ? r.thread.summary.title : null),
  },
  {
    name: "draft a summary for the agent that answered",
    request: (c) => ({
      kind: "draftSummary",
      threadId: id(c, "asked"),
      providerId: SIMULATOR_ID,
    }),
  },
  {
    name: "send a summary that is too long",
    request: (c) => ({
      kind: "sendPrompt",
      threadId: id(c, "asked"),
      connectionId: LOCAL,
      providerId: SIMULATOR_ID,
      model: null,
      effort: null,
      text: "hi",
      summary: "x".repeat(defaults.limits.agentSummaryMaxChars + 1),
      attachments: [],
    }),
  },
  {
    name: "stop a turn that has ended",
    request: (c) => ({ kind: "stopTurn", threadId: id(c, "asked") }),
  },
  ...aboutRefused.map(([name, about]) => askAbout(name, about)),
  { name: "disconnect", request: () => ({ kind: "disconnect", connectionId: SANDBOX }) },
  {
    name: "disconnect the local connection",
    request: () => ({ kind: "disconnect", connectionId: LOCAL }),
  },
  askAbout("ask about an unknown table of a closed connection", {
    kind: "table",
    table: { schema: "", name: MISSING },
  }),
  {
    name: "run on a connection that is not connected",
    request: (c) => ({
      kind: "runArtifact",
      artifactId: id(c, "artifact"),
      sql: SELECT,
      params: [],
    }),
  },
  {
    name: "delete a thread",
    request: (c) => ({ kind: "deleteThread", threadId: id(c, "thread") }),
  },
  {
    name: "list threads after delete",
    request: () => ({ kind: "listThreads", projectId: PROJECT, search: null }),
  },

  // Requests that must be refused, with the same code from both.
  {
    name: "connect to an unknown connection",
    request: () => ({ kind: "connect", connectionId: MISSING }),
  },
  {
    name: "read the catalog of an unknown connection",
    request: () => ({ kind: "getCatalog", connectionId: MISSING, refresh: false }),
  },
  {
    name: "list threads of an unknown project",
    request: () => ({ kind: "listThreads", projectId: MISSING, search: null }),
  },
  {
    name: "create a thread in an unknown project",
    request: () => ({ kind: "createThread", projectId: MISSING, title: null }),
  },
  { name: "read an unknown thread", request: () => ({ kind: "getThread", threadId: MISSING }) },
  {
    name: "update an unknown thread",
    request: () => ({ kind: "updateThread", threadId: MISSING, title: "x", pinned: null }),
  },
  {
    name: "delete an unknown thread",
    request: () => ({ kind: "deleteThread", threadId: MISSING }),
  },
  {
    name: "read an unknown artifact",
    request: () => ({ kind: "getArtifact", artifactId: MISSING }),
  },
  {
    name: "open an unknown artifact",
    request: () => ({ kind: "openArtifact", artifactId: MISSING }),
  },
  {
    name: "create an artifact on an unknown connection",
    request: () => ({
      kind: "createArtifact",
      connectionId: MISSING,
      threadId: null,
      title: "x",
      sql: SELECT,
      params: [],
    }),
  },
  {
    name: "run an unknown artifact",
    request: () => ({ kind: "runArtifact", artifactId: MISSING, sql: SELECT, params: [] }),
  },
  { name: "cancel an unknown query", request: () => ({ kind: "cancelQuery", queryId: MISSING }) },
  {
    name: "read a page of an unknown result",
    request: () => ({ kind: "getPage", resultId: MISSING, sequence: 0 }),
  },
  {
    name: "read a value of an unknown result",
    request: () => ({ kind: "getCellValue", resultId: MISSING, row: 0, columnId: "c0" }),
  },
  {
    name: "copy an unknown artifact",
    request: () => ({ kind: "copyArtifact", artifactId: MISSING, connectionId: LOCAL }),
  },
  {
    name: "save an unknown artifact",
    request: () => ({ kind: "saveQuery", artifactId: MISSING, title: "x" }),
  },
  {
    name: "delete an unknown saved query",
    request: () => ({ kind: "deleteSavedQuery", savedQueryId: MISSING }),
  },
  {
    name: "pair a program",
    request: () => ({ kind: "pairClient", projectId: PROJECT, name: " Editor " }),
    capture: keep("program", (r) => (r.kind === "pairClient" ? r.client.id : undefined)),
    settleMs: SETTLE_MS,
    compareEvents: true,
    exact: (r) => (r.kind === "pairClient" ? r.client.name : null),
  },
  {
    name: "choose the program of an unknown agent",
    request: () => ({ kind: "chooseProgram", providerId: MISSING }),
  },
  {
    name: "forget the program of an unknown agent",
    request: () => ({ kind: "forgetProgram", providerId: MISSING }),
  },
  { name: "add the sample", request: () => ({ kind: "addSample" }) },
  {
    name: "add the sample again",
    request: () => ({ kind: "addSample" }),
    exact: (response) => response.kind === "addSample" && response.connection.name,
  },
  { name: "read a problem report", request: () => ({ kind: "getProblemReport" }) },
  { name: "list paired programs", request: () => ({ kind: "listClients" }) },
  {
    name: "pair a second program with the same name",
    request: () => ({ kind: "pairClient", projectId: PROJECT, name: "editor" }),
  },
  {
    name: "pair a program without a name",
    request: () => ({ kind: "pairClient", projectId: PROJECT, name: " " }),
  },
  {
    name: "pair a program with an unknown project",
    request: () => ({ kind: "pairClient", projectId: MISSING, name: "Other" }),
  },
  {
    name: "remove a program",
    request: (c) => ({ kind: "removeClient", clientId: id(c, "program") }),
    settleMs: SETTLE_MS,
    compareEvents: true,
  },
  {
    name: "remove an unknown program",
    request: () => ({ kind: "removeClient", clientId: MISSING }),
  },
  { name: "revoke an unknown grant", request: () => ({ kind: "revokeGrant", grantId: MISSING }) },
  {
    name: "resolve an unknown access request",
    request: () => ({
      kind: "resolveAccess",
      accessRequestId: MISSING,
      allow: false,
      deniedColumns: [],
    }),
  },
  {
    name: "draft a change",
    request: () => ({
      kind: "draftChange",
      connectionId: LOCAL,
      title: "Disable an account",
      sql: "UPDATE accounts SET status = 'inactive' WHERE id = 1",
    }),
    settleMs: SETTLE_MS,
    compareEvents: true,
  },
  {
    name: "draft a change that only reads",
    request: () => ({ kind: "draftChange", connectionId: LOCAL, title: "Read", sql: SELECT }),
  },
  {
    name: "draft a change without a name",
    request: () => ({
      kind: "draftChange",
      connectionId: LOCAL,
      title: " ",
      sql: "UPDATE accounts SET status = 'inactive' WHERE id = 1",
    }),
  },
  {
    name: "ask whether a computed result can be edited",
    request: (c) => ({ kind: "getEditing", resultId: id(c, "result") }),
  },
  {
    name: "edit a computed result",
    request: (c) => ({
      kind: "draftEdits",
      resultId: id(c, "result"),
      edits: [{ row: 0, columnId: "c0", value: "2" }],
    }),
  },
  {
    name: "ask whether an unknown result can be edited",
    request: () => ({ kind: "getEditing", resultId: MISSING }),
  },
  {
    name: "add a row to an unknown result",
    request: () => ({ kind: "draftNewRow", resultId: MISSING, values: [] }),
  },
  {
    name: "delete rows of an unknown result",
    request: () => ({ kind: "draftDeletion", resultId: MISSING, rows: [0] }),
  },
  {
    name: "edit an unknown result",
    request: () => ({ kind: "draftEdits", resultId: MISSING, edits: [] }),
  },
  ...(["revertReceipt", "checkOutcome", "forgetRecovery"] as const).map((kind) => ({
    name: `${kind} of an unknown receipt`,
    request: () => ({ kind, receiptId: MISSING }),
  })),
  {
    name: "settle an unknown receipt",
    request: () => ({ kind: "settleOutcome", receiptId: MISSING, saved: true }),
  },
  {
    name: "read an unknown proposal",
    request: () => ({ kind: "getProposal", proposalId: MISSING }),
  },
  {
    name: "discard an unknown proposal",
    request: () => ({ kind: "discardProposal", proposalId: MISSING }),
  },
  {
    name: "copy an unknown proposal",
    request: () => ({ kind: "copyProposal", proposalId: MISSING, connectionId: LOCAL }),
  },
  {
    name: "test an unknown proposal on a dump",
    request: () => ({ kind: "testOnDump", proposalId: MISSING, connectionId: DUMP }),
  },
  {
    name: "draft a change for production",
    request: () => ({
      kind: "draftChange",
      connectionId: PRODUCTION,
      title: "Disable an account",
      sql: "UPDATE accounts SET status = 'inactive' WHERE id = 1",
    }),
    capture: keep("change", (r) => (r.kind === "draftChange" ? r.proposal.id : undefined)),
    settleMs: SETTLE_MS,
  },
  {
    name: "test it on a connection that is no dump",
    request: (c) => ({ kind: "testOnDump", proposalId: id(c, "change"), connectionId: SANDBOX }),
  },
  {
    name: "test it on the dump",
    request: (c) => ({ kind: "testOnDump", proposalId: id(c, "change"), connectionId: DUMP }),
    capture: keep("test", (r) => (r.kind === "testOnDump" ? r.proposal.id : undefined)),
    settleMs: SETTLE_MS,
    compareEvents: true,
  },
  {
    name: "test a test",
    request: (c) => ({ kind: "testOnDump", proposalId: id(c, "test"), connectionId: DUMP }),
  },
  {
    name: "open the review of a change for production",
    request: (c) => ({ kind: "openReview", proposalId: id(c, "change") }),
  },
  {
    name: "open the review of an unknown proposal",
    request: () => ({ kind: "openReview", proposalId: MISSING }),
  },
  {
    name: "send a prompt to an unknown thread",
    request: () => ({
      kind: "sendPrompt",
      threadId: MISSING,
      connectionId: LOCAL,
      providerId: SIMULATOR_ID,
      model: null,
      effort: null,
      text: "hi",
      summary: null,
      attachments: [],
    }),
  },
  {
    name: "draft a summary of an unknown thread",
    request: (c) => ({
      kind: "draftSummary",
      threadId: MISSING,
      providerId: SIMULATOR_ID,
    }),
  },
  {
    name: "draft a summary for an unknown provider",
    request: (c) => ({ kind: "draftSummary", threadId: id(c, "asked"), providerId: MISSING }),
  },
  {
    name: "stop a turn on an unknown thread",
    request: () => ({ kind: "stopTurn", threadId: MISSING }),
  },
  {
    name: "set an unknown default connection",
    request: () => ({ kind: "setDefaultConnection", projectId: PROJECT, connectionId: MISSING }),
  },
];
