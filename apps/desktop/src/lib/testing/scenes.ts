import {
  MirnoClient,
  defaults,
  type AccountCreation,
  type ChangeAction,
  type ProposalState,
} from "@mirno/contracts";
import type { Component } from "svelte";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../../App.svelte";
import ReviewApp from "../../components/review/ReviewApp.svelte";
import SetupApp from "../../components/setup/SetupApp.svelte";
import { prefs } from "../prefs.svelte";
import { SetupClient } from "../setup/client";
import Charts from "./Charts.svelte";
import Components from "./Components.svelte";
import { FIXTURE_NAMES, fixture, type Fixture, type FixtureName } from "./fixtures";
import { createMemoryTransport } from "./memory-transport";
import { createMemoryReview, sampleTest, type MemoryReviewOptions } from "./review-memory";
import { existing } from "./setup-harness";
import { createMemorySetupTransport, passedReport, type MemorySetupOptions } from "./setup-memory";
import { until } from "./wait";

/** Opens one state of a window and comes back when it shows. */
export type Scenes = Record<string, () => Promise<void>>;

/** Draws a window in the frame that `index.html` gives it, which is as high as the window. */
async function draw<Props extends Record<string, unknown>>(
  window: Component<Props>,
  props: Props,
): Promise<void> {
  // Named as properties, because a window can have one that is called like an option of `render`.
  const options = { props } as Parameters<typeof render<Component<Props>>>[1];
  const { container } = await render(window, options);
  container.id = "app";
}

type Role = Parameters<typeof page.getByRole>[0];

const press = (role: Role, name: string | RegExp) =>
  page
    .getByRole(role, { name, exact: typeof name === "string" })
    .first()
    .click();
const shows = (selector: string) => until(() => document.querySelector(selector) !== null);

const LONG = "Kundendatenbankverwaltungsübersicht für wöchentliche Neuanmeldungen nach Ländern";

/** A name as long as the service takes, as in a translation. */
const long = (name: string, max: number) => `${name} ${LONG}`.slice(0, max);
const { nameMaxChars, projectNameMaxChars } = defaults.setup;
const { threadTitleMaxChars } = defaults.limits;

/** A server with more databases than fit, one of them new and one of them gone. */
function withManyDatabases({ seed, open }: Fixture): Fixture {
  const dump = seed.connections.find((one) => one.environment === "productionDump");
  if (!dump) throw new Error("The sample has no dump.");
  const server = { id: "srv_dumps", name: "Dump server" };
  const count = defaults.connectionPicker.searchFrom * 3;
  const dumps = Array.from({ length: count }, (_, index) => ({
    ...dump,
    id: `con_dump_${index}`,
    name: index === 0 ? long("crm", nameMaxChars) : `crm_dump_${index}`,
    server,
    missing: index === 1,
    newOnServer: 2,
  }));
  return { open, seed: { ...seed, connections: [...seed.connections, ...dumps] } };
}

function withLongNames({ seed, open }: Fixture): Fixture {
  return {
    open,
    seed: {
      ...seed,
      projects: seed.projects.map((p) => ({ ...p, name: long(p.name, projectNameMaxChars) })),
      connections: seed.connections.map((c) => ({ ...c, name: long(c.name, nameMaxChars) })),
      threads: (seed.threads ?? []).map((t) => ({
        ...t,
        title: long(t.title, threadTitleMaxChars),
      })),
      artifacts: (seed.artifacts ?? []).map((t) => ({
        ...t,
        title: long(t.title, threadTitleMaxChars),
      })),
      proposals: (seed.proposals ?? []).map((t) => ({
        ...t,
        title: long(t.title, threadTitleMaxChars),
      })),
    },
  };
}

async function openWindow(
  name: FixtureName,
  change: (from: Fixture) => Fixture = (from) => from,
): Promise<void> {
  const { seed, open } = change(fixture(name));
  prefs.setWelcomed(name !== "first-start");
  const transport = createMemoryTransport(seed, { agentDelayMs: 0 });
  await draw(App, {
    client: new MirnoClient(transport),
    transport,
    startupError: null,
    initial: open,
  });
  await shows("main, [role='main']");
}

/** A question answered in the conversation, which has the window. */
async function openAnswer(): Promise<void> {
  await openWindow("fresh");
  await page
    .getByRole("textbox", { name: "Message the agent" })
    .fill("Show weekly signups by country for the last eight complete weeks.");
  await press("button", "Send");
  await shows("section[aria-label^='Result: '] [role='img']");
}

const onPostgres = ({ seed, open }: Fixture): Fixture => ({
  open,
  seed: { ...seed, connections: seed.connections.map((c) => ({ ...c, dialect: "postgres" })) },
});

async function openExplorer(change?: (from: Fixture) => Fixture): Promise<void> {
  await openWindow("fresh", change);
  await showProjectPane();
  await press("tab", "Explorer");
  await shows("[role='tree'] [aria-level='2']");
}

/** Presses a button that the row of `accounts` shows only under the pointer. */
async function pressInRow(name: string): Promise<void> {
  await page
    .getByRole("treeitem", { name: /^accounts/ })
    .first()
    .hover();
  await press("button", name);
}

async function followFirstRow(): Promise<void> {
  await page.getByRole("gridcell").first().click({ button: "right" });
  await press("menuitem", /^Follow this row/);
}

/** Opens a row of the Explorer with its arrow, which opens nothing else. */
async function openRow(name: RegExp): Promise<void> {
  const row = page.getByRole("treeitem", { name }).first().element();
  row.querySelector<HTMLElement>(".twisty")!.click();
  await until(() => row.getAttribute("aria-expanded") === "true");
}

const withoutAgent = ({ seed, open }: Fixture): Fixture => ({
  open,
  seed: {
    ...seed,
    providers: seed.providers.map((p) => ({ ...p, status: { kind: "notInstalled" } })),
  },
});

const signedOut = ({ seed, open }: Fixture): Fixture => ({
  open,
  seed: {
    ...seed,
    providers: seed.providers.map((p) => ({
      ...p,
      status: { kind: "notAuthenticated", version: "1.0.0" },
    })),
  },
});

/** A window with rows of a table that can be edited. */
async function openRows(change?: (from: Fixture) => Fixture, table = "accounts"): Promise<void> {
  await openWindow("fresh", change);
  await press("button", "New SQL tab");
  await page.getByRole("textbox", { name: /SQL/ }).first().click();
  await userEvent.keyboard(`SELECT * FROM ${table}`);
  await press("button", /Run/);
  await shows("[role='grid'] [role='gridcell']");
}

/** The form for a new row, with a value that its column does not take. */
async function openNewRow(): Promise<void> {
  await openRows(undefined, "events");
  await press("button", "Add row");
  await page.getByRole("textbox", { name: "account_id", exact: true }).fill("one");
  await press("button", "Review row");
  await shows("form[aria-label='New row'] [role='alert']");
}

/** Opens the project pane where the window is too narrow to keep it open. */
async function showProjectPane(): Promise<void> {
  const show = page.getByRole("button", { name: "Show project pane" });
  if (show.elements().length > 0) await show.click();
  await shows("aside[aria-label='Project']");
}

/** The Chart tab of a table, where the agent is asked and answers. */
async function openChartTab(change?: (from: Fixture) => Fixture): Promise<void> {
  await openRows(change);
  await press("tab", "Chart");
}

async function askForChart(): Promise<void> {
  await openChartTab();
  await press("button", "Rows by status");
  await shows("section[aria-label='Chart from the agent'] [role='img']");
}

/** An empty SQL tab with this text, which ran when `run` is true. */
async function openSql(
  sql: string,
  run: boolean,
  change?: (from: Fixture) => Fixture,
): Promise<void> {
  await openWindow("fresh", change);
  await press("button", "New SQL tab");
  const editor = page.getByRole("textbox", { name: /SQL/ }).first();
  await editor.click();
  if (sql) await userEvent.keyboard(sql);
  if (run) await press("button", /Run/);
}

const answered = (label: string) => shows(`section[aria-label="${label}"] .card`);

const inSettings = (section: string) => async () => {
  await openWindow("program-request");
  await showProjectPane();
  await press("button", "Settings");
  await press("button", section);
};

const inRail = (view: string) => async () => {
  await openWindow("receipt");
  await showProjectPane();
  await press("tab", view);
};

/** The welcome, as far as this screen. The one before it is left with this button. */
async function openWelcome(
  leave: (string | RegExp)[],
  title: string,
  change?: (from: Fixture) => Fixture,
): Promise<void> {
  await openWindow("first-start", change);
  for (const button of leave) await press("button", button);
  await until(() => document.querySelector("#welcome-title")?.textContent === title);
}
const TO_DATABASE = ["Get started", "Continue"];

export const WINDOW_SCENES: Scenes = {
  ...Object.fromEntries(FIXTURE_NAMES.map((name) => [name, () => openWindow(name)])),
  "welcome: agent": () => openWelcome(["Get started"], "Your agent"),
  "welcome: no agent": () => openWelcome(["Get started"], "Your agent", withoutAgent),
  "welcome: database": () => openWelcome(TO_DATABASE, "Your first database"),
  "welcome: setting up": async () => {
    await openWelcome(TO_DATABASE, "Your first database");
    await press("button", /^Connect a database/);
    await shows("[role='dialog'] [role='status'] p, [role='dialog'] [role='alert']");
  },
  "welcome: question": () =>
    openWelcome([...TO_DATABASE, /^Explore the sample shop/], "Ask your first question"),
  "welcome: question without an agent": () =>
    openWelcome(
      ["Get started", "Continue without an agent", /^Explore the sample shop/],
      "Look around first",
      withoutAgent,
    ),
  "long names: a result": () => openWindow("investigation", withLongNames),
  "long names: a preview": () => openWindow("preview", withLongNames),
  "long names: a request": () => openWindow("program-request", withLongNames),
  "settings: appearance": inSettings("Appearance"),
  "settings: access": inSettings("Access grants"),
  "settings: providers": inSettings("Providers"),
  "settings: programs": inSettings("Programs"),
  "settings: shortcuts": inSettings("Shortcuts"),
  "settings: help": inSettings("Help"),
  "settings: help with a newer version": async () => {
    await openWindow("fresh", ({ seed, open }) => ({
      open,
      seed: { ...seed, newestRelease: "9.0.0" },
    }));
    await showProjectPane();
    await press("button", "Settings");
    await press("button", "Help");
    await press("button", "Check for updates");
    await shows("[aria-labelledby='help-updates'] .primary");
  },
  "settings: about": inSettings("About"),
  "rail: explorer": inRail("Explorer"),
  "rail: saved": inRail("Saved"),
  "rail: changes": inRail("Changes"),
  "project menu": async () => {
    await openWindow("fresh");
    await showProjectPane();
    await press("button", /Change project/);
    await shows("[role='menu']");
  },
  "the picker of databases": async () => {
    await openWindow("fresh");
    await showProjectPane();
    await press("button", /Change the current database/);
    await shows("[role='listbox']");
  },
  "many databases of one server": async () => {
    await openWindow("fresh", withManyDatabases);
    await showProjectPane();
    await press("button", /Change the current database/);
    await shows("[role='combobox']");
  },
  "the model picker": async () => {
    await openWindow("investigation");
    await userEvent.keyboard(
      "{Meta>}{Shift>}m{/Shift}{/Meta}{Control>}{Shift>}m{/Shift}{/Control}",
    );
    await shows("[role='menu'][aria-label='Agent and model']");
  },
  "thread menu": async () => {
    await openWindow("investigation");
    await showProjectPane();
    await press("button", "Actions for Weekly signups");
    await shows("[role='menu']");
  },
  "command palette": async () => {
    await openWindow("fresh");
    await userEvent.keyboard("{Meta>}k{/Meta}{Control>}k{/Control}");
    await shows("[role='dialog']");
  },
  "the form for a chart": async () => {
    await openWindow("investigation");
    await shows(".rebuild summary");
    document.querySelector<HTMLElement>(".rebuild summary")?.click();
    await shows("form[aria-label='Chart settings'] select");
  },
  "result as a table": async () => {
    await openWindow("investigation");
    await press("tab", "Table");
    await shows("[role='grid']");
  },
  "result as a plan": async () => {
    await openWindow("investigation");
    await press("tab", "Explain");
  },
  "rows of a table": () => openRows(),
  "what an agent can draw": async () => {
    await openChartTab();
    await shows("section.ask .ideas");
  },
  "a chart from the agent": askForChart,
  "a chart that needs access": async () => {
    await openWindow("investigation", ({ seed, open }) => ({
      open,
      seed: { ...seed, grants: [] },
    }));
    await shows("section.ask .ideas");
    await press("button", "Pick a chart for me");
    await shows("[data-decision='pending']");
  },
  "a chart without an agent": async () => {
    await openChartTab(withoutAgent);
    await shows("form[aria-label='Chart settings'] select");
  },
  "a table from the Explorer": async () => {
    await openWindow("fresh");
    await showProjectPane();
    await press("tab", "Explorer");
    await page
      .getByRole("treeitem", { name: /^accounts/ })
      .first()
      .dblClick();
    await shows("[role='grid'] [role='gridcell']");
  },
  "the Explorer of a PostgreSQL database": async () => {
    await openExplorer(onPostgres);
    for (const name of [/^Functions/, /^Types/, /^accounts/]) await openRow(name);
  },
  "the structure of a table": async () => {
    await openExplorer();
    await pressInRow("Structure of accounts");
    await shows("section[aria-label='Definition'] table");
  },
  "the code of a function": async () => {
    await openExplorer(onPostgres);
    await openRow(/^Functions/);
    await press("treeitem", /^signups_between/);
    await shows("section[aria-label='Definition'] .code");
  },
  "a row and the rows that belong to it": async () => {
    await openRows();
    await followFirstRow();
    await shows("section.left button.found");
  },
  "a row that a person came to": async () => {
    await openWindow("large-database");
    await showProjectPane();
    await press("tab", "Explorer");
    await openRow(/^Area: orders/);
    await page
      .getByRole("treeitem", { name: /^order_items/ })
      .first()
      .dblClick();
    await shows("[role='grid'] [role='gridcell']");
    await followFirstRow();
    await shows("section.left button.found");
    document.querySelector<HTMLElement>("section.left button.found")!.click();
    await shows("section.right button.found");
  },
  "a map of one table": async () => {
    await openExplorer();
    await pressInRow("Map of accounts");
    await shows(".map .box");
  },
  "a map of all tables": async () => {
    await openExplorer();
    await press("button", "Show how the tables of Local connect");
    await shows(".map .box");
  },
  "the areas of a large database": async () => {
    await openWindow("large-database");
    await showProjectPane();
    await press("tab", "Explorer");
    await press("button", "Show how the tables of Local connect");
    await shows(".map .areas li");
  },
  "a map in the conversation": async () => {
    await openWindow("fresh");
    await page
      .getByRole("textbox", { name: "Message the agent" })
      .fill("Show how the accounts table connects to the others.");
    await press("button", "Send");
    await shows("section[aria-label^='Map: '] .box");
  },
  "a first question": async () => {
    await openWindow("fresh");
    await press("textbox", "Message the agent");
    await shows("[role='main'] textarea:focus");
  },
  "an answer in the conversation": openAnswer,
  "an answer that was opened": async () => {
    await openAnswer();
    await press("button", /^Open /);
    await shows("main[aria-label='Workspace'] [role='img']");
  },
  "where an answer came from": async () => {
    await openAnswer();
    await press("button", /^Open /);
    await press("button", "Details");
    await shows("[aria-label='Where this result came from'] dl");
  },
  "no agent": async () => {
    await openWindow("fresh", withoutAgent);
    await shows("main[aria-label='Workspace']");
  },
  "an open cell editor": async () => {
    await openRows();
    await page.getByRole("gridcell").nth(1).dblClick();
    await shows("[role='grid'] :is(input, textarea)");
  },
  "the values of a cell": async () => {
    await openRows();
    await page.getByRole("gridcell", { name: "active", exact: true }).first().dblClick();
    await shows("[role='grid'] [role='listbox']");
  },
  "the menu of a cell": async () => {
    await openRows();
    await page.getByRole("gridcell").nth(1).click({ button: "right" });
    await shows("[role='menu'][aria-label='Cell']");
  },
  "the export menu": async () => {
    await openRows();
    await press("button", "Export");
    await shows("[role='menu'][aria-label='Export']");
  },
  "the value inspector": async () => {
    await openRows();
    await page.getByRole("gridcell").nth(1).click();
    await userEvent.keyboard("{Enter}");
    await shows("aside[aria-label='Value inspector']");
  },
  "the list of open tabs": async () => {
    await openRows();
    await press("button", "New SQL tab");
    await press("button", /open tabs/);
    await shows("[role='menu']");
  },
  "no agent installed": async () => {
    await openWindow("fresh", withoutAgent);
    await shows("ul[aria-label='Agents']");
  },
  "no agent signed in": async () => {
    await openWindow("fresh", signedOut);
    await shows("ul[aria-label='Agents']");
  },
  "a new tab": () => openSql("", false),
  "a new tab without an agent": () => openSql("", false, withoutAgent),
  "a query from the agent": async () => {
    await openSql("", false);
    await page
      .getByRole("textbox", { name: "Describe what you want to know" })
      .fill("Which country gained the most signups last week?");
    await press("button", "Ask");
    await answered("Query from the agent");
  },
  "a corrected query": async () => {
    await openSql("SELECT * FROM acounts", true);
    await press("button", "Fix it for me");
    await answered("Query from the agent");
  },
  "a new row": openNewRow,
  "new rows to approve": async () => {
    await openWindow("preview", previewOf("insert"));
    await shows("ul[aria-label='Values of the new rows']");
  },
  "rows to delete": async () => {
    await openWindow("preview", previewOf("delete"));
    await shows("ul[aria-label='Values of the rows to delete']");
  },
  "a change to describe": async () => {
    await openRows();
    await press("button", "Describe a change");
    await shows(".change-ask input");
  },
  "a change from the agent": async () => {
    await openRows();
    await press("button", "Describe a change");
    await page
      .getByRole("textbox", { name: "Describe a change" })
      .fill("Set status to inactive where id is 3");
    await press("button", "Ask");
    await answered("Change from the agent");
  },
  "a plan": async () => {
    await openRows();
    await press("tab", "Explain");
    await press("button", "Explain it to me");
    await shows("section[aria-label='Explanation from the agent'] p");
  },
  "a table the agent described": async () => {
    await openExplorer();
    await pressInRow("Structure of accounts");
    await press("button", "What is it for?");
    await shows("section[aria-label='About accounts'] p");
  },
  "a change the agent looked at": async () => {
    await openWindow("preview");
    await press("button", "What should I check?");
    await shows("section[aria-label='About this change'] p");
  },
  "a failed run": async () => {
    await openWindow("fresh");
    await press("button", "New SQL tab");
    await page.getByRole("textbox", { name: /SQL/ }).first().click();
    await userEvent.keyboard("SELECT * FROM nothing");
    await press("button", /Run/);
    await shows("[role='alert']");
  },
};

/** The preview of the sample, as if it added or deleted its rows. */
function rowsPreviewed(action: ChangeAction, state: ProposalState): ProposalState {
  if (state.kind !== "previewed") return state;
  const { plan } = state;
  const rows = plan.rows.map((row) =>
    action === "insert" ? { ...row, key: [], before: [] } : { ...row, after: [] },
  );
  const filledIn = action === "insert" ? plan.keyColumns : [];
  return { ...state, plan: { ...plan, action, rows, filledIn } };
}

function previewOf(action: ChangeAction) {
  return ({ seed, open }: Fixture): Fixture => ({
    open,
    seed: {
      ...seed,
      proposals: (seed.proposals ?? []).map((p) => ({
        ...p,
        state: rowsPreviewed(action, p.state),
      })),
    },
  });
}

/** The state of the previewed sample, for the review window. */
function reviewOf(action: ChangeAction): MemoryReviewOptions {
  const { seed } = previewOf(action)(fixture("preview"));
  return { finds: seed.proposals![0]!.state };
}

const openReview = (options: MemoryReviewOptions) => async () => {
  const transport = createMemoryReview(options);
  await draw(ReviewApp, {
    transport,
    startupError: null,
    proposalId: "prp_accounts",
    show: () => undefined,
  });
  await shows("main");
};

const failed: ProposalState = {
  kind: "failed",
  error: { code: "DATABASE_ERROR", message: "The database could not apply the change." },
};

export const REVIEW_SCENES: Scenes = {
  "a preview": openReview({}),
  "new rows in the review": openReview(reviewOf("insert")),
  "rows to delete in the review": openReview(reviewOf("delete")),
  "a preview after a test": openReview({ subject: { tests: [sampleTest()] } }),
  "a refused change": openReview({
    finds: { kind: "ineligible", reason: "accounts has a trigger." },
  }),
  "an expired preview": openReview({ state: { kind: "expired" } }),
  "a change that failed": openReview({ state: failed }),
  "a discarded change": openReview({ state: { kind: "discarded" } }),
  "a saved change": async () => {
    await openReview({})();
    await press("button", "Approve 3 updates once");
    await until(() => document.body.innerText.includes("Saved"));
  },
};

const openSetup = (options: MemorySetupOptions) => async () => {
  await draw(SetupApp, {
    client: new SetupClient(createMemorySetupTransport(options)),
    startupError: null,
    target: { projectId: "prj_mine", connectionId: options.draft?.connectionId ?? null },
  });
  await shows("form, main");
};

/** A new connection with its first step filled in. */
const reachable = () => existing({ connectionId: null, baseRevision: null, name: "" });

/** A login that can write: agents need another account. */
const canWrite = (creation: AccountCreation) =>
  passedReport({
    agentAccess: { kind: "refused", reasons: ["This account can change data."] },
    accountCreation: creation,
    accessScript: { kind: "script", sql: "CREATE ROLE mirno_reader;", notes: ["Run it once."] },
  });

async function toPurpose(options: MemorySetupOptions = {}): Promise<void> {
  await openSetup({ draft: reachable(), ...options })();
  await press("button", "Continue");
  await until(() => document.body.innerText.includes("What is this database?"));
}

async function toAgents(options: MemorySetupOptions = {}): Promise<void> {
  await toPurpose(options);
  await press("radio", "Local");
  await press("button", "Continue");
  await until(() => document.body.innerText.includes("What may agents do here?"));
}

const DUMPS = ["crm_dump", "shop_dump", "wiki_dump"];

/** A server without a database typed, so the first step lists them. */
async function toDatabases(): Promise<void> {
  const draft = reachable();
  if (draft.endpoint.kind === "postgres") draft.endpoint.server.database = "";
  await openSetup({
    draft,
    reports: [
      passedReport({ databases: DUMPS, server: null, tables: null, identity: "notChecked" }),
      passedReport(),
    ],
  })();
  await press("button", "Continue");
  await until(() => document.body.innerText.includes("Which databases do you want?"));
}

export const SETUP_SCENES: Scenes = {
  "a new connection": openSetup({}),
  "a stored connection": openSetup({
    draft: existing(),
    secrets: { password: "stored", sshPassphrase: "notSet" },
  }),
  "a checked connection": async () => {
    await openSetup({ draft: existing(), reports: [passedReport()] })();
    await press("button", "Test connection");
    await until(() => document.body.innerText.includes("Connected."));
  },
  "a new connection that works": async () => {
    await openSetup({ draft: reachable() })();
    await press("button", "Test connection");
    await until(() => document.body.innerText.includes("Connected. Read"));
  },
  "a form with missing input": async () => {
    await openSetup({})();
    await press("button", "Continue");
    await shows("[aria-invalid='true']");
  },
  "a check that failed": async () => {
    await openSetup({
      draft: reachable(),
      reports: [
        passedReport({
          outcome: "failed",
          steps: [{ step: "login", status: "failed", message: "The server refused the login." }],
          server: null,
          tables: null,
        }),
      ],
    })();
    await press("button", "Continue");
    await until(() => document.body.innerText.includes("refused the login"));
  },
  "what a new database is": () => toPurpose(),
  "what agents may do on a new connection": () => toAgents(),
  "accounts that Mirno creates": () => toAgents({ reports: [canWrite({ kind: "possible" })] }),
  "a login that cannot create accounts": () =>
    toAgents({ reports: [canWrite({ kind: "impossible", reason: "It cannot." })] }),
  "accounts that were created": async () => {
    await toAgents({ reports: [canWrite({ kind: "possible" })] });
    await press("button", "Add connection");
    await until(() => document.body.innerText.includes("Mirno created"));
  },
  "the databases of a server": async () => {
    await toDatabases();
    await press("checkbox", "crm_dump");
  },
  "databases that were added": async () => {
    await toDatabases();
    await press("button", "Choose all 3");
    await press("button", "Continue");
    await until(() => document.body.innerText.includes("What are these databases?"));
    await press("radio", "Test copy");
    await press("checkbox", /^New copies replace these databases/);
    await press("button", "Continue");
    await until(() => document.body.innerText.includes("What may agents do here?"));
    await press("button", "Add 3 databases");
    await until(() => document.body.innerText.includes("Added 3"));
  },
  "the other databases of a stored connection": async () => {
    await openSetup({
      draft: existing(),
      sameServer: ["crm_dump"],
      reports: [passedReport({ databases: DUMPS, newDatabases: ["wiki_dump"] })],
    })();
    await press("button", "List the databases");
    await until(() => document.body.innerText.includes("shop_dump"));
  },
  "the columns to hide from agents": async () => {
    await toAgents();
    await press("button", "Choose others");
    await shows("input[type='search']");
  },
  "a connection that was added": async () => {
    await toAgents();
    await press("button", "Add connection");
    await until(() => document.body.innerText.includes("Added "));
  },
};

export const SHARED_SCENES: Scenes = {
  "the shared views": async () => void (await render(Components, {})),
  "every kind of chart": async () => {
    await render(Charts, {});
    await until(() => {
      const plots = [...document.querySelectorAll(".plot")];
      return plots.length > 0 && plots.every((plot) => plot.querySelector("svg path"));
    });
  },
};

export const ALL_SCENES: Scenes = {
  ...WINDOW_SCENES,
  ...REVIEW_SCENES,
  ...SETUP_SCENES,
  ...SHARED_SCENES,
};
