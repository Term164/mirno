import type { CheckReport } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { FINGERPRINT, SAMPLE_PROJECTS, passedReport } from "../testing/setup-memory";
import { SECRET, existing, fill, focusAsked, open, sent } from "../testing/setup-harness";
import type { SetupState } from "./state.svelte";

const failed = passedReport({
  outcome: "failed",
  steps: [{ step: "login", status: "failed", message: "Login failed." }],
  server: null,
  identity: "notChecked",
  identityToken: null,
  agentAccess: { kind: "notChecked" },
  tables: null,
});

function server(state: SetupState): void {
  state.values.host = "db.example.test";
  state.values.database = "billing";
  state.values.user = "reader";
}

function unfit(message: string): CheckReport {
  const report = passedReport();
  report.steps.push({ step: "changeAccount", status: "warning", message });
  return report;
}

describe("the step that connects", () => {
  it("connects and goes on, with a name taken from the database", async () => {
    const { state, transport } = await open();
    expect(state.guided).toBe(true);
    expect(state.wizard.number).toBe(1);
    server(state);
    await state.wizard.next();
    expect(state.wizard.step).toBe("purpose");
    expect(state.values.name).toBe("billing");
    expect(sent(transport.requests, "checkDraft")[0]?.draft.name).toBe("billing");
    expect(focusAsked(state.wizard.focusStep)).toBe(true);
  });

  it("asks only for what it shows", async () => {
    const { state } = await open();
    await state.wizard.next();
    expect(state.wizard.step).toBe("connect");
    expect(state.fields.of("host")).toMatch(/Enter/);
    expect(focusAsked(state.fields.focusFirst)).toBe(true);
    server(state);
    await state.wizard.next();
    // The next step does not open with complaints about fields nobody has seen.
    expect(state.fields.of("environment")).toBeNull();
  });

  it("follows the database with the suggested name, and leaves a typed one alone", async () => {
    const { state } = await open();
    server(state);
    await state.wizard.next();
    state.wizard.back();
    state.values.database = "shop";
    await state.wizard.next();
    expect(state.values.name).toBe("shop");
    state.values.name = "Mine";
    state.wizard.back();
    state.values.database = "billing";
    await state.wizard.next();
    expect(state.values.name).toBe("Mine");
  });

  it("does not connect again when nothing it needs has changed", async () => {
    const { state, transport } = await open();
    server(state);
    await state.wizard.next();
    state.values.environment = "local";
    state.wizard.back();
    await state.wizard.next();
    expect(state.wizard.step).toBe("purpose");
    expect(sent(transport.requests, "checkDraft")).toHaveLength(1);
  });

  it("stays when the check fails, and can go on without it", async () => {
    const { state } = await open({ reports: [failed] });
    server(state);
    expect(state.wizard.skipOffered).toBe(false);
    await state.wizard.next();
    expect(state.wizard.step).toBe("connect");
    expect(state.wizard.holding).toBe(true);
    expect(state.wizard.skipOffered).toBe(true);
    state.wizard.skip();
    expect(state.wizard.step).toBe("purpose");
    expect(state.wizard.holding).toBe(false);
  });

  it("does not go on without a check past an SSH host key nobody confirmed", async () => {
    const needsKey = passedReport({
      outcome: "needsHostKey",
      steps: [{ step: "sshHostKey", status: "needsConfirmation", message: "Compare the key." }],
      hostKey: { algorithm: "ssh-ed25519", fingerprint: FINGERPRINT, pinnedFingerprint: null },
      server: null,
      tables: null,
    });
    const { state } = await open({ reports: [needsKey, passedReport()] });
    server(state);
    Object.assign(state.values, { ssh: true, sshHost: "jump.example.test", sshPort: "22" });
    state.values.sshUser = "me";
    await state.wizard.next();
    expect(state.wizard.step).toBe("connect");
    expect(state.wizard.skipOffered).toBe(false);
    // The yes to the key is what the person was asked for, so the step goes on with it.
    await state.acceptHostKey();
    expect(state.pins.key).toBe(FINGERPRINT);
    expect(state.wizard.step).toBe("purpose");
  });

  it("stops once to show a warning", async () => {
    const warned = passedReport({
      steps: [
        { step: "connect", status: "passed", message: "Connected." },
        { step: "catalog", status: "warning", message: "Permission denied." },
      ],
      tables: null,
    });
    const { state, transport } = await open({ reports: [warned] });
    server(state);
    await state.wizard.next();
    expect(state.wizard.step).toBe("connect");
    expect(state.wizard.holding).toBe(true);
    await state.wizard.next();
    expect(state.wizard.step).toBe("purpose");
    expect(sent(transport.requests, "checkDraft")).toHaveLength(1);
  });

  it("says nothing of an account for changes while nobody knows what the database is", async () => {
    const { state } = await open({ reports: [unfit("It owns objects.")] });
    server(state);
    state.values.changeUser = "writer";
    await state.wizard.next();
    expect(state.wizard.step).toBe("purpose");
  });
});

describe("testing the connection", () => {
  it("stays on the step, and going on does not connect again", async () => {
    const { state, transport } = await open();
    server(state);
    await state.wizard.test();
    expect(state.wizard.step).toBe("connect");
    expect(state.wizard.holding).toBe(false);
    expect(state.connectionReport?.outcome).toBe("connected");
    await state.wizard.next();
    expect(state.wizard.step).toBe("purpose");
    expect(sent(transport.requests, "checkDraft")).toHaveLength(1);
  });

  it("connects each time it is asked to", async () => {
    const { state, transport } = await open();
    server(state);
    await state.wizard.test();
    await state.wizard.test();
    expect(sent(transport.requests, "checkDraft")).toHaveLength(2);
  });

  it("asks for what is missing first", async () => {
    const { state, transport } = await open();
    await state.wizard.test();
    expect(state.fields.of("host")).toMatch(/Enter/);
    expect(state.wizard.holding).toBe(false);
    expect(sent(transport.requests, "checkDraft")).toHaveLength(0);
  });

  it("shows where it stopped, and clears that once it works", async () => {
    const { state } = await open({ reports: [failed, passedReport()] });
    server(state);
    await state.wizard.test();
    expect(state.wizard.holding).toBe(true);
    expect(state.wizard.skipOffered).toBe(true);
    await state.wizard.test();
    expect(state.wizard.holding).toBe(false);
    expect(state.wizard.skipOffered).toBe(false);
  });

  it("stays on the step after the yes to an SSH host key", async () => {
    const needsKey = passedReport({
      outcome: "needsHostKey",
      steps: [{ step: "sshHostKey", status: "needsConfirmation", message: "Compare the key." }],
      hostKey: { algorithm: "ssh-ed25519", fingerprint: FINGERPRINT, pinnedFingerprint: null },
      server: null,
      tables: null,
    });
    const { state } = await open({ reports: [needsKey, passedReport()] });
    server(state);
    Object.assign(state.values, { ssh: true, sshHost: "jump.example.test", sshPort: "22" });
    state.values.sshUser = "me";
    await state.wizard.test();
    await state.acceptHostKey();
    expect(state.wizard.step).toBe("connect");
    expect(state.connectionReport?.outcome).toBe("connected");
  });
});

describe("the step that says what the database is", () => {
  async function atPurpose(options: Parameters<typeof open>[0] = {}) {
    const opened = await open(options);
    server(opened.state);
    await opened.state.wizard.next();
    return opened;
  }

  it("needs an answer", async () => {
    const { state } = await atPurpose();
    await state.wizard.next();
    expect(state.wizard.step).toBe("purpose");
    expect(state.fields.of("environment")).toMatch(/Choose/);
    state.chooseEnvironment("local");
    await state.wizard.next();
    expect(state.wizard.step).toBe("agents");
    expect(state.values.restricted).toHaveLength(2);
  });

  it("makes the project whose name was typed", async () => {
    const { state } = await atPurpose({
      projects: SAMPLE_PROJECTS.filter((project) => project.sampleData),
    });
    state.values.projectId = null;
    state.chooseEnvironment("local");
    expect(state.projectEditor.form?.mode).toBe("create");
    await state.wizard.next();
    expect(state.wizard.step).toBe("purpose");
    state.projectEditor.form!.name = "Shop";
    await state.wizard.next();
    expect(state.project?.name).toBe("Shop");
    expect(state.wizard.step).toBe("agents");
  });

  it("looks at the account for changes again, and stops once when it does not fit", async () => {
    const { state, transport } = await atPurpose({
      reports: [passedReport(), unfit("It owns objects.")],
    });
    state.values.changeUser = "writer";
    state.wizard.back();
    await state.wizard.next();
    state.chooseEnvironment("production");
    await state.wizard.next();
    expect(state.wizard.step).toBe("purpose");
    expect(state.wizard.holding).toBe(true);
    const checks = sent(transport.requests, "checkDraft").length;
    await state.wizard.next();
    expect(state.wizard.step).toBe("agents");
    expect(sent(transport.requests, "checkDraft")).toHaveLength(checks);
  });
});

describe("the step about agents", () => {
  async function atAgents(options: Parameters<typeof open>[0] = {}) {
    const opened = await open(options);
    server(opened.state);
    await opened.state.wizard.next();
    opened.state.chooseEnvironment("local");
    await opened.state.wizard.next();
    expect(opened.state.wizard.step).toBe("agents");
    return opened;
  }

  it("asks unless the person decides otherwise, and saves what they chose", async () => {
    const { state, transport } = await atAgents({ confirmMs: 20 });
    expect(state.values.agentReads).toBe("ask");
    state.values.agentReads = "withoutAsking";
    const adding = state.wizard.next();
    expect(state.wait).toBe("reading");
    await adding;
    expect(state.wait).toBe("none");
    expect(state.finished).toBe(true);
    const save = sent(transport.requests, "saveDraft")[0];
    expect(save?.draft).toMatchObject({
      agentReads: "withoutAsking",
      environment: "local",
      name: "billing",
      restrictedColumns: [
        { table: "accounts", column: "password_hash" },
        { table: "accounts", column: "recovery_code" },
      ],
    });
  });

  it("goes back to asking when the database is not a local one after all", async () => {
    const { state } = await atAgents();
    state.values.agentReads = "withoutAsking";
    state.wizard.back();
    state.chooseEnvironment("sandbox");
    expect(state.values.agentReads).toBe("ask");
    state.values.agentReads = "never";
    state.chooseEnvironment("production");
    expect(state.values.agentReads).toBe("never");
  });

  it("goes back to the name when it is taken", async () => {
    const { state } = await atAgents({
      saveErrors: [{ code: "NAME_TAKEN", message: "This project has a connection called that." }],
    });
    await state.wizard.next();
    expect(state.wizard.step).toBe("purpose");
    expect(state.fields.of("name")).toMatch(/called that/);
  });

  it("goes back to the password when the service wants it again", async () => {
    const refuse = { password: false };
    const { state } = await atAgents({ refuseKeep: refuse });
    refuse.password = true;
    await state.wizard.next();
    expect(state.wizard.step).toBe("connect");
    expect(state.fields.of("password")).toMatch(/again/);
  });

  it("keeps everything when the save is refused", async () => {
    const { state } = await atAgents({
      saveErrors: [{ code: "PERMISSION_DENIED", message: "It was not confirmed." }],
    });
    state.typeSecret("password", SECRET);
    await state.wizard.next();
    expect(state.finished).toBe(false);
    expect(state.wizard.step).toBe("agents");
    expect(state.failed?.error.message).toBe("It was not confirmed.");
    expect(state.values.restricted).toHaveLength(2);
  });
});

describe("a stored connection", () => {
  it("is edited on one page", async () => {
    const { state } = await open({ draft: existing() });
    expect(state.guided).toBe(false);
    fill(state);
    await state.save();
    expect(state.finished).toBe(false);
  });
});
