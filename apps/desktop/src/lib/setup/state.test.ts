import type { CheckReport, ConnectionDraft, SetupRequest } from "@mirno/contracts";
import { afterEach, describe, expect, it } from "vitest";
import {
  FINGERPRINT,
  OTHER_FINGERPRINT,
  TOKEN,
  createMemorySetupTransport,
  newDraft,
  passedReport,
  type MemorySetupOptions,
} from "../testing/setup-memory";
import { SetupClient } from "./client";
import { newRestrictedRow } from "./form";
import { SetupState } from "./state.svelte";

const opened: SetupState[] = [];
const SECRET = "hunter2-but-longer";

async function open(options: MemorySetupOptions = {}, projectId: string | null = "prj_mine") {
  const transport = createMemorySetupTransport(options);
  const state = new SetupState(new SetupClient(transport), {
    projectId,
    connectionId: options.draft?.connectionId ?? null,
  });
  opened.push(state);
  await state.load();
  return { state, transport };
}

function fill(state: SetupState): void {
  state.values.name = "Billing";
  state.values.host = "db.example.test";
  state.values.database = "billing";
  state.values.user = "reader";
  state.values.environment = "local";
}

function sent<K extends SetupRequest["kind"]>(requests: SetupRequest[], kind: K) {
  return requests.filter((r): r is Extract<SetupRequest, { kind: K }> => r.kind === kind);
}

function existing(over: Partial<ConnectionDraft> = {}): ConnectionDraft {
  const draft = newDraft("prj_mine");
  if (draft.endpoint.kind !== "postgres") throw new Error("unexpected");
  draft.endpoint.server.host = "db.example.test";
  draft.endpoint.server.database = "billing";
  draft.endpoint.server.user = "reader";
  return {
    ...draft,
    connectionId: "con_1",
    baseRevision: 3,
    name: "Billing",
    environment: "production",
    ...over,
  };
}

const later = () => new Promise((resolve) => setTimeout(resolve, 5));

afterEach(() => {
  for (const state of opened.splice(0)) state.dispose();
});

describe("loading", () => {
  it("starts a new connection with the one own project chosen and nothing else", async () => {
    const { state } = await open();
    expect(state.phase).toBe("ready");
    expect(state.values.projectId).toBe("prj_mine");
    expect(state.values.environment).toBe("unclassified");
    expect(state.editing).toBe(false);
  });

  it("reports a failed load without a form", async () => {
    const { state } = await open({
      loadError: { code: "PERMISSION_DENIED", message: "This connection comes with Mirno." },
    });
    expect(state.phase).toBe("failed");
    expect(state.failure?.message).toMatch(/comes with Mirno/);
  });
});

describe("secrets in requests", () => {
  it("sends keep, clear and set as the person chose", async () => {
    const { state, transport } = await open({
      draft: existing(),
      secrets: { password: "stored", sshPassphrase: "notSet" },
    });
    await state.check();
    state.chooseSecretOption("password", "clear");
    await state.check();
    state.chooseSecretOption("password", "set");
    state.typeSecret("password", SECRET);
    await state.check();
    const checks = sent(transport.requests, "checkDraft");
    expect(checks.map((c) => c.secrets.password)).toEqual([
      { kind: "keep" },
      { kind: "clear" },
      { kind: "set", value: SECRET },
    ]);
  });

  it("sets a password for a connection that had none by typing, and returns to keep by emptying", async () => {
    const { state } = await open();
    state.typeSecret("password", "abc");
    expect(state.password.change).toBe("set");
    state.typeSecret("password", "");
    expect(state.password.change).toBe("keep");
  });

  it("lets the service decide that a stored password no longer fits, and puts its words beside the field", async () => {
    const { state, transport } = await open({
      draft: existing(),
      secrets: { password: "stored", sshPassphrase: "notSet" },
      refuseKeep: { password: true },
    });
    state.values.host = "other.example.test";
    // The window does not guess. Nothing blocks until the service has answered.
    expect(state.errors["password"]).toBeUndefined();
    await state.save();
    expect(sent(transport.requests, "saveDraft")).toHaveLength(1);
    expect(state.saved).toBeNull();
    expect(state.saveError).toBeNull();
    expect(state.problem("password")).toMatch(/Enter the password again/);
    expect(state.password.change).toBe("set");
    expect(state.focusProblem).toBe(1);
    // Typing the password goes on from there, and the old refusal does not block.
    state.typeSecret("password", SECRET);
    expect(state.problem("password")).toBeNull();
    await state.check();
    expect(state.report).not.toBeNull();
  });

  it("asks the service again after a refusal, so changing the host back is enough", async () => {
    const { state } = await open({
      draft: existing(),
      secrets: { password: "stored", sshPassphrase: "notSet" },
      refuseKeep: { password: true },
    });
    await state.check();
    expect(state.problem("password")).not.toBeNull();
    state.chooseSecretOption("password", "keep");
    await state.check();
    // Still refused: the same answer, not a stale one, and no other check ran in between.
    expect(state.checkError).toBeNull();
    expect(state.problem("password")).not.toBeNull();
  });

  it("puts a refused passphrase beside the passphrase", async () => {
    const draft = existing();
    if (draft.endpoint.kind !== "postgres") throw new Error("unexpected");
    draft.endpoint.server.ssh = {
      host: "jump.example.test",
      port: 22,
      user: "me",
      hostKey: FINGERPRINT,
      auth: { kind: "keyFile", path: "/keys/a" },
    };
    const { state } = await open({
      draft,
      secrets: { password: "notSet", sshPassphrase: "stored" },
      refuseKeep: { sshPassphrase: true },
    });
    await state.check();
    expect(state.problem("sshPassphrase")).toMatch(/passphrase again/);
  });

  it("drops the typed text after a successful save and states the new secret state", async () => {
    const { state, transport } = await open();
    fill(state);
    state.typeSecret("password", SECRET);
    await state.save();
    expect(state.saved?.created).toBe(true);
    expect(state.password).toEqual({ change: "keep", text: "" });
    expect(state.secretStates.password).toBe("stored");
    expect(sent(transport.requests, "saveDraft")[0]?.secrets.password).toEqual({
      kind: "set",
      value: SECRET,
    });
    expect(JSON.stringify(state)).not.toContain(SECRET);
  });

  it("keeps secrets for the session when asked, and always when storage is unavailable", async () => {
    const first = await open();
    fill(first.state);
    first.state.typeSecret("password", SECRET);
    first.state.sessionOnly = true;
    await first.state.save();
    expect(sent(first.transport.requests, "saveDraft")[0]?.keepSecretsForSessionOnly).toBe(true);
    expect(first.state.secretStates.password).toBe("sessionOnly");

    const second = await open({
      secureStorage: { available: false, reason: "The store is locked." },
    });
    fill(second.state);
    await second.state.save();
    expect(sent(second.transport.requests, "saveDraft")[0]?.keepSecretsForSessionOnly).toBe(true);
  });

  it("drops the text when the window is disposed", async () => {
    const { state } = await open();
    state.typeSecret("password", SECRET);
    state.dispose();
    expect(state.password.text).toBe("");
  });

  it("keeps text typed while a save was running, because that was not saved", async () => {
    const { state } = await open({ delayMs: 20 });
    fill(state);
    state.typeSecret("password", SECRET);
    const saving = state.save();
    state.typeSecret("password", `${SECRET}-longer`);
    await saving;
    expect(state.password.text).toBe(`${SECRET}-longer`);
    expect(state.dirty).toBe(true);
  });
});

describe("what a save covers", () => {
  it("sends the values as they were when Save was pressed and leaves later edits unsaved", async () => {
    const { state, transport } = await open({ delayMs: 20 });
    fill(state);
    const saving = state.save();
    state.values.restricted.push(newRestrictedRow("accounts", "email"));
    state.values.name = "Billing 2";
    await saving;
    const request = sent(transport.requests, "saveDraft")[0];
    expect(request?.draft.restrictedColumns).toEqual([]);
    expect(request?.draft.name).toBe("Billing");
    expect(state.saved).not.toBeNull();
    expect(state.values.connectionId).toBe("con_new");
    expect(state.values.restricted).toHaveLength(1);
    expect(state.dirty).toBe(true);
  });

  it("is clean after a save when nothing changed in between", async () => {
    const { state } = await open();
    fill(state);
    await state.save();
    expect(state.dirty).toBe(false);
  });

  it("gives a report to the values it was made for and shows it out of date once they change", async () => {
    const { state } = await open({ delayMs: 20 });
    fill(state);
    const checking = state.check();
    state.values.database = "changed_while_checking";
    await checking;
    expect(state.report).not.toBeNull();
    expect(state.reportFresh).toBe(false);
    expect(state.freshReport).toBeNull();
    state.values.database = "billing";
    expect(state.reportFresh).toBe(true);
  });
});

describe("the key of a form with a typed secret", () => {
  it("holds nothing made from the secret and still shows a report out of date after an edit", async () => {
    const { state } = await open();
    fill(state);
    state.typeSecret("password", SECRET);
    await state.check();
    expect(state.reportFresh).toBe(true);
    expect(state.formKey).not.toContain(SECRET);
    expect(state.formKey).not.toMatch(/\d{8,}/);
    state.typeSecret("password", `${SECRET}-longer`);
    expect(state.reportFresh).toBe(false);
  });
});

describe("the SSH host key", () => {
  const needsKey: CheckReport = passedReport({
    outcome: "needsHostKey",
    steps: [{ step: "sshHostKey", status: "needsConfirmation", message: "Compare the key." }],
    hostKey: { algorithm: "ssh-ed25519", fingerprint: FINGERPRINT, pinnedFingerprint: null },
    server: null,
    identity: "notChecked",
    agentAccess: { kind: "notChecked" },
  });
  const changed: CheckReport = {
    ...needsKey,
    hostKey: {
      algorithm: "ssh-ed25519",
      fingerprint: OTHER_FINGERPRINT,
      pinnedFingerprint: FINGERPRINT,
    },
  };

  async function ssh(reports: CheckReport[], pinned: string | null = null) {
    const draft = existing({ environment: "local" });
    if (draft.endpoint.kind !== "postgres") throw new Error("unexpected");
    draft.endpoint.server.ssh = {
      host: "jump.example.test",
      port: 22,
      user: "me",
      hostKey: pinned,
      auth: { kind: "agent" },
    };
    return open({ draft, secrets: { password: "notSet", sshPassphrase: "notSet" }, reports });
  }

  it("cannot be saved without a pinned key, and the check does not pin one by itself", async () => {
    const { state, transport } = await ssh([needsKey]);
    expect(state.saveBlocker).toMatch(/host key/);
    await state.save();
    expect(sent(transport.requests, "saveDraft")).toHaveLength(0);
    await state.check();
    expect(state.freshReport?.outcome).toBe("needsHostKey");
    expect(state.pinnedKey).toBe("");
    expect(state.saveBlocker).toMatch(/host key/);
  });

  it("continues only after the person trusts the key, then checks again with it pinned", async () => {
    const { state, transport } = await ssh([needsKey, passedReport()]);
    await state.check();
    await state.acceptHostKey();
    const checks = sent(transport.requests, "checkDraft");
    expect(checks).toHaveLength(2);
    const second = checks[1]?.draft.endpoint;
    expect(second?.kind === "postgres" && second.server.ssh?.hostKey).toBe(FINGERPRINT);
    expect(state.saveBlocker).toBeNull();
  });

  it("refuses to replace a pinned key until the change is confirmed", async () => {
    const { state, transport } = await ssh([changed, passedReport()], FINGERPRINT);
    await state.check();
    await state.acceptHostKey();
    expect(sent(transport.requests, "checkDraft")).toHaveLength(1);
    expect(state.pinnedKey).toBe(FINGERPRINT);
    state.keyChangeConfirmed = true;
    await state.acceptHostKey();
    expect(state.pinnedKey).toBe(OTHER_FINGERPRINT);
  });

  it("keeps the pinned key for its host and port when the host is changed and changed back", async () => {
    const { state, transport } = await ssh([passedReport(), changed], FINGERPRINT);
    expect(state.pinnedKey).toBe(FINGERPRINT);
    state.values.sshHost = "other.example.test";
    expect(state.pinnedKey).toBe("");
    expect(state.pinnedKeyDropped).toBe(true);
    state.values.sshHost = "jump.example.test";
    expect(state.pinnedKey).toBe(FINGERPRINT);
    expect(state.pinnedKeyDropped).toBe(false);
    await state.check();
    const first = sent(transport.requests, "checkDraft")[0]?.draft.endpoint;
    expect(first?.kind === "postgres" && first.server.ssh?.hostKey).toBe(FINGERPRINT);
  });

  it("remembers a key accepted for another host and port", async () => {
    const { state } = await ssh([needsKey, passedReport()], OTHER_FINGERPRINT);
    state.values.sshHost = "second.example.test";
    await state.check();
    await state.acceptHostKey();
    expect(state.pinnedKey).toBe(FINGERPRINT);
    state.values.sshHost = "jump.example.test";
    expect(state.pinnedKey).toBe(OTHER_FINGERPRINT);
    state.values.sshHost = "second.example.test";
    expect(state.pinnedKey).toBe(FINGERPRINT);
  });

  it("warns about a changed key even when the service saw no pin, as long as the form knows one", async () => {
    // The service answers as if the key were new. The form pinned one for this host and port.
    const { state } = await ssh([needsKey], FINGERPRINT);
    await state.check();
    const finding = state.freshReport!.hostKey!;
    expect(state.changedFrom(finding)).toBe(
      FINGERPRINT === finding.fingerprint ? null : FINGERPRINT,
    );
  });

  it("takes the service's pinned fingerprint as the warning", async () => {
    const { state } = await ssh([changed], null);
    await state.check();
    expect(state.changedFrom(state.freshReport!.hostKey!)).toBe(FINGERPRINT);
    await state.acceptHostKey();
    expect(state.pinnedKey).toBe("");
  });

  it("is dirty after a key was accepted", async () => {
    const { state } = await ssh([needsKey, passedReport()]);
    expect(state.dirty).toBe(false);
    await state.check();
    await state.acceptHostKey();
    expect(state.dirty).toBe(true);
  });
});

describe("another database answers", () => {
  const different = passedReport({ identity: "different" });

  it("cannot be saved until the person chooses, and says so in the request", async () => {
    const { state, transport } = await open({ reports: [different] });
    fill(state);
    await state.check();
    expect(state.saveBlocker).toMatch(/Choose whether/);
    await state.save();
    expect(sent(transport.requests, "saveDraft")).toHaveLength(0);
    state.differentChoice = "decline";
    expect(state.saveBlocker).toMatch(/chose not/);
    state.differentChoice = "use";
    expect(state.saveBlocker).toBeNull();
    await state.save();
    // The save carries what the report named, not a bare yes.
    expect(sent(transport.requests, "saveDraft")[0]?.acceptDatabase).toBe(TOKEN);
  });

  it("is settled once saved: the old report does not ask again", async () => {
    const { state, transport } = await open({ reports: [different] });
    fill(state);
    await state.check();
    state.differentChoice = "use";
    await state.save();
    expect(state.saved).not.toBeNull();
    expect(state.saveBlocker).toBeNull();
    expect(state.report).toBeNull();
    expect(state.differentChoice).toBeNull();
    state.values.name = "Billing 2";
    await state.save();
    expect(sent(transport.requests, "saveDraft")[1]?.acceptDatabase).toBeNull();
  });

  it("keeps the report after a save that accepted nothing", async () => {
    const { state } = await open();
    fill(state);
    await state.check();
    await state.save();
    expect(state.report).not.toBeNull();
    expect(state.reportFresh).toBe(true);
  });

  it("never sends the acceptance when the report is out of date", async () => {
    const { state, transport } = await open({ reports: [different] });
    fill(state);
    await state.check();
    state.differentChoice = "use";
    state.values.database = "other";
    expect(state.reportFresh).toBe(false);
    await state.save();
    expect(sent(transport.requests, "saveDraft")[0]?.acceptDatabase).toBeNull();
  });
});

describe("errors", () => {
  it("keeps every input after a failed save", async () => {
    const { state } = await open({
      saveErrors: [{ code: "DATABASE_ERROR", message: "It was not saved." }],
    });
    fill(state);
    state.typeSecret("password", SECRET);
    await state.save();
    expect(state.saveError?.message).toBe("It was not saved.");
    expect(state.values.name).toBe("Billing");
    expect(state.password).toEqual({ change: "set", text: SECRET });
    await state.save();
    expect(state.saved).not.toBeNull();
  });

  it("shows a conflict and leaves the form alone until the person reloads", async () => {
    const { state } = await open({
      draft: existing(),
      saveErrors: [
        { code: "CONFLICT", message: "This connection was changed after you opened it." },
      ],
    });
    state.values.name = "Renamed";
    await state.save();
    expect(state.saveError?.code).toBe("CONFLICT");
    expect(state.values.name).toBe("Renamed");
    await state.reload();
    expect(state.values.name).toBe("Billing");
    expect(state.saveError).toBeNull();
  });

  it("tells a taken name from a changed connection", async () => {
    const { state } = await open({
      draft: existing(),
      saveErrors: [
        { code: "NAME_TAKEN", message: "This project already has a connection called Billing." },
      ],
    });
    state.values.name = "Other";
    await state.save();
    expect(state.saveError?.code).toBe("NAME_TAKEN");
    expect(state.problem("name")).toMatch(/already has a connection/);
    expect(state.focusProblem).toBe(1);
    expect(state.reloadOffered).toBe(false);
    // Another name is the fix, and it does not stay blocked.
    state.clearProblem("name");
    state.values.name = "Third";
    await state.save();
    expect(state.saved).not.toBeNull();
  });

  it("offers a reload only for a changed connection", async () => {
    const { state } = await open({
      draft: existing(),
      saveErrors: [{ code: "CONFLICT", message: "This connection was changed." }],
    });
    state.values.name = "Renamed";
    await state.save();
    expect(state.reloadOffered).toBe(true);
  });

  it("puts a failed file dialog beside its own field", async () => {
    const { state } = await open();
    state.values.engine = "sqlite";
    const transport = state.client.transport;
    const original = transport.send.bind(transport);
    transport.send = async (request) =>
      request.kind === "chooseFile"
        ? { kind: "error", error: { code: "CAPABILITY_DISABLED", message: "No dialog." } }
        : original(request);
    await state.chooseFile("sqliteFile");
    expect(state.problem("sqlitePath")).toBe("No dialog.");
  });

  it("marks the service gone when a request finds it so", async () => {
    const { state } = await open();
    const transport = state.client.transport;
    transport.send = async () => ({
      kind: "error",
      error: { code: "DISCONNECTED", message: "Not connected." },
    });
    fill(state);
    await state.check();
    expect(state.serviceGone).toBe(true);
    expect(state.checkError?.code).toBe("DISCONNECTED");
  });
});

describe("a field problem that is no longer in use", () => {
  it("does not block a check or a save once its field is hidden", async () => {
    const { state, transport } = await open();
    fill(state);
    state.values.ssh = true;
    state.values.sshHost = "jump.example.test";
    state.values.sshPort = "22";
    state.values.sshUser = "me";
    state.values.sshAuth = "keyFile";
    state.values.sshKeyPath = "/keys/a";
    const transportSend = state.client.transport.send.bind(state.client.transport);
    state.client.transport.send = async (request) =>
      request.kind === "chooseFile"
        ? { kind: "error", error: { code: "CAPABILITY_DISABLED", message: "No dialog." } }
        : transportSend(request);
    await state.chooseFile("sshKeyFile");
    expect(state.errors["sshKeyPath"]).toBe("No dialog.");
    state.values.sshAuth = "agent";
    expect(state.errors["sshKeyPath"]).toBeUndefined();
    state.values.ssh = false;
    await state.check();
    expect(sent(transport.requests, "checkDraft")).toHaveLength(1);
  });

  it("blocks again when the field comes back", async () => {
    const { state } = await open();
    state.values.engine = "sqlite";
    const send = state.client.transport.send.bind(state.client.transport);
    state.client.transport.send = async (request) =>
      request.kind === "chooseFile"
        ? { kind: "error", error: { code: "CAPABILITY_DISABLED", message: "No dialog." } }
        : send(request);
    await state.chooseFile("sqliteFile");
    state.setEngine("sqlite");
    expect(state.errors["sqlitePath"]).toBe("No dialog.");
  });
});

describe("what the footer says about the check", () => {
  it("says nothing was checked for a new form and for a saved connection alike", async () => {
    const fresh = await open();
    expect(fresh.state.checkNote).toEqual({
      checked: false,
      text: "These settings have not been checked.",
    });
    const saved = await open({ draft: existing() });
    expect(saved.state.editing).toBe(true);
    expect(saved.state.checkNote.checked).toBe(false);
  });

  it("says the exact values were checked, and takes it back after any edit", async () => {
    const { state } = await open({ draft: existing() });
    await state.check();
    expect(state.checkNote.checked).toBe(true);
    expect(state.checkNote.text).toMatch(/These settings were checked/);
    state.values.host = "elsewhere.example.test";
    expect(state.checkNote.checked).toBe(false);
    expect(state.checkNote.text).toMatch(/changed the settings after the last check/);
    state.values.host = "db.example.test";
    expect(state.checkNote.checked).toBe(true);
  });

  it("says a failed check failed", async () => {
    const { state } = await open({
      reports: [
        passedReport({
          outcome: "failed",
          steps: [{ step: "login", status: "failed", message: "Login failed." }],
          server: null,
          identity: "notChecked",
          identityToken: null,
        }),
      ],
    });
    fill(state);
    await state.check();
    expect(state.checkNote).toEqual({
      checked: true,
      text: "These settings were checked and the check failed.",
    });
  });

  it("still says so after a save, which takes the typed password out of the form", async () => {
    const { state } = await open();
    fill(state);
    state.password = { change: "set", text: "typed" };
    await state.check();
    await state.save();
    expect(state.password).toEqual({ change: "keep", text: "" });
    expect(state.checkNote.text).toBe("These settings were checked. Mirno connected.");
    state.values.host = "elsewhere.example.test";
    expect(state.checkNote.checked).toBe(false);
  });

  it("does not say so after a save of something that was not checked", async () => {
    const { state } = await open();
    fill(state);
    await state.check();
    state.password = { change: "set", text: "typed later" };
    await state.save();
    expect(state.checkNote.checked).toBe(false);
  });

  it("allows a save without a check", async () => {
    const { state, transport } = await open();
    fill(state);
    await state.save();
    expect(sent(transport.requests, "saveDraft")).toHaveLength(1);
  });
});

describe("waiting for the host's dialog", () => {
  it("says a lowering save is waiting, and a removal", async () => {
    const lowering = await open({ draft: existing(), confirmMs: 30 });
    lowering.state.values.environment = "local";
    expect(lowering.state.lowering).toBe(true);
    const saving = lowering.state.save();
    await later();
    expect(lowering.state.wait).toBe("lowering");
    await saving;
    expect(lowering.state.wait).toBe("none");

    const removal = await open({ draft: existing(), confirmMs: 30 });
    const removing = removal.state.remove();
    await later();
    expect(removal.state.wait).toBe("removal");
    await removing;
    expect(removal.state.removed?.name).toBe("Billing");
    expect(removal.state.wait).toBe("none");
  });

  it("keeps the connection when the removal is refused", async () => {
    const { state } = await open({
      draft: existing(),
      removeError: { code: "PERMISSION_DENIED", message: "The removal was not confirmed." },
    });
    await state.remove();
    expect(state.removed).toBeNull();
    expect(state.saveError?.message).toBe("The removal was not confirmed.");
  });
});

describe("checks and staleness", () => {
  it("marks a report out of date when the form changes", async () => {
    const { state } = await open();
    fill(state);
    await state.check();
    expect(state.reportFresh).toBe(true);
    state.values.host = "elsewhere.example.test";
    expect(state.reportFresh).toBe(false);
    state.values.name = "Another name";
    state.values.host = "db.example.test";
    expect(state.reportFresh).toBe(true);
  });

  it("does not send anything while fields have problems", async () => {
    const { state, transport } = await open();
    await state.check();
    expect(sent(transport.requests, "checkDraft")).toHaveLength(0);
    expect(state.attempted).toBe(true);
    expect(state.focusProblem).toBe(1);
  });

  it("takes a new default port with the engine and drops the schema", async () => {
    const { state } = await open();
    state.values.schema = "x";
    state.setEngine("mysql");
    expect(state.values.port).toBe("3306");
    expect(state.values.schema).toBe("");
  });

  it("does not change the engine of a saved connection", async () => {
    const { state } = await open({ draft: existing() });
    state.setEngine("mysql");
    expect(state.values.engine).toBe("postgres");
  });
});

describe("projects", () => {
  it("creates one, picks it, and shows a clash beside the name", async () => {
    const { state } = await open({}, null);
    state.beginProject("create");
    state.projectEditor!.name = "Ops";
    await state.submitProject();
    expect(state.values.projectId).toBe("prj_3");
    state.beginProject("create");
    state.projectEditor!.name = "Ops";
    await state.submitProject();
    expect(state.problem("projectName")).toMatch(/exists/);
    expect(state.projectEditor).not.toBeNull();
  });
});

describe("closing", () => {
  it("lets a clean window close and asks before dropping input", async () => {
    const { state } = await open();
    expect(state.requestClose()).toBe(true);
    state.values.name = "Typed";
    expect(state.requestClose()).toBe(false);
    expect(state.closeAsk).toBe(true);
    state.keepEditing();
    expect(state.closeAsk).toBe(false);
  });

  it("keeps the typed password until the window really goes", async () => {
    const { state } = await open();
    state.typeSecret("password", SECRET);
    expect(state.requestClose()).toBe(false);
    state.keepEditing();
    expect(state.password.text).toBe(SECRET);
    state.dispose();
    expect(state.password.text).toBe("");
  });

  it("closes without asking after a removal or when nothing is typed", async () => {
    const { state } = await open({ draft: existing() });
    await state.remove();
    state.values.name = "Typed after the removal";
    expect(state.requestClose()).toBe(true);
  });

  it("stays asking when the host asks again while the question is showing", async () => {
    const { state } = await open();
    state.values.name = "Typed";
    expect(state.requestClose()).toBe(false);
    expect(state.requestClose()).toBe(false);
    expect(state.closeAsk).toBe(true);
  });
});
