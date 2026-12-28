import type { CheckReport } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { SECRET, existing, fill, focusAsked, open, sent } from "../testing/setup-harness";
import { passedReport } from "../testing/setup-memory";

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

describe("a connection URL", () => {
  it("does not take typed passwords along to another server", async () => {
    const { state } = await open();
    fill(state);
    state.typeSecret("password", SECRET);
    state.typeSecret("changePassword", SECRET);
    expect(state.takeUrl("postgres://reader@other.example.test/shop")).toBe(true);
    expect(state.values.host).toBe("other.example.test");
    expect(state.secrets.inputs.password).toEqual({ change: "keep", text: "" });
    expect(state.secrets.inputs.changePassword).toEqual({ change: "keep", text: "" });
  });

  it("changes nothing when it cannot be read", async () => {
    const { state } = await open();
    fill(state);
    state.typeSecret("password", SECRET);
    const { host } = state.values;
    expect(state.takeUrl("postgres://reader:p@s/x@other.example.test/shop")).toBe(true);
    expect(state.values.host).toBe(host);
    expect(state.secrets.inputs.password.text).toBe(SECRET);
  });
});

describe("a connection URL that does not fit", () => {
  it("is refused for another engine than the saved connection has", async () => {
    const { state } = await open({ draft: existing() });
    expect(state.takeUrl(`mysql://root:${SECRET}@other.example.test/shop`)).toBe(true);
    expect(state.values.engine).toBe("postgres");
    expect(state.values.host).toBe("db.example.test");
    expect(state.fields.of("host")).toMatch(/engine cannot change/);
    expect(state.unsaved).toBe(false);
    expect(state.takeUrl("postgres://reader@other.example.test/shop")).toBe(true);
    expect(state.values.host).toBe("other.example.test");
  });

  it("does not hold up a file after the engine was switched", async () => {
    const { state, transport } = await open();
    state.values.name = "Billing";
    state.takeUrl("redis://db.example.test");
    state.setEngine("sqlite");
    state.values.sqlitePath = "/data/shop.db";
    await state.check();
    expect(sent(transport.requests, "checkDraft")).toHaveLength(1);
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
    expect(state.failed?.error.message).toBe("It was not saved.");
    expect(state.values.name).toBe("Billing");
    expect(state.secrets.inputs.password).toEqual({ change: "set", text: SECRET });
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
    expect(state.failed?.error.code).toBe("CONFLICT");
    expect(state.values.name).toBe("Renamed");
    await state.reload();
    expect(state.values.name).toBe("Billing");
    expect(state.failed).toBeNull();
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
    expect(state.failed?.error.code).toBe("NAME_TAKEN");
    expect(state.fields.of("name")).toMatch(/already has a connection/);
    expect(focusAsked(state.fields.focusFirst)).toBe(true);
    expect(state.reloadOffered).toBe(false);
    // Another name is the fix, and it does not stay blocked.
    state.fields.clear("name");
    state.values.name = "Third";
    await state.save();
    expect(state.saved).not.toBeNull();
  });

  it("forgets a taken name when another project is chosen", async () => {
    const { state } = await open({
      saveErrors: [
        { code: "NAME_TAKEN", message: "This project already has a connection called Billing." },
      ],
    });
    fill(state);
    await state.save();
    expect(state.fields.of("name")).toMatch(/already has/);
    state.chooseProject("prj_other");
    expect(state.values.projectId).toBe("prj_other");
    expect(state.fields.of("name")).toBeNull();
    expect(state.failed).toBeNull();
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
    expect(state.fields.of("sqlitePath")).toBe("No dialog.");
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
    expect(state.checkSession.error?.code).toBe("DISCONNECTED");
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
    expect(state.fields.all["sshKeyPath"]).toBe("No dialog.");
    state.values.sshAuth = "agent";
    expect(state.fields.all["sshKeyPath"]).toBeUndefined();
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
    expect(state.fields.all["sqlitePath"]).toBe("No dialog.");
  });
});

describe("waiting for the host's dialog", () => {
  it("says a lowering save is waiting, and a removal", async () => {
    const lowering = await open({ draft: existing(), confirmMs: 30 });
    lowering.state.values.environment = "local";
    expect(lowering.state.lowering).toBe(true);
    const saving = lowering.state.save();
    expect(lowering.state.wait).toBe("lowering");
    await saving;
    expect(lowering.state.wait).toBe("none");

    const removal = await open({ draft: existing(), confirmMs: 30 });
    const removing = removal.state.remove();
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
    expect(state.failed?.error.message).toBe("The removal was not confirmed.");
  });
});

describe("what a save and a failure say", () => {
  it("tells a failed removal from a failed save", async () => {
    const removal = await open({
      draft: existing(),
      removeError: { code: "PERMISSION_DENIED", message: "The removal was not confirmed." },
    });
    await removal.state.remove();
    expect(removal.state.failed?.step).toBe("removal");
    const save = await open({ saveErrors: [{ code: "DATABASE_ERROR", message: "No." }] });
    fill(save.state);
    await save.state.save();
    expect(save.state.failed?.step).toBe("save");
  });

  it("knows a new name from a save that changed nothing", async () => {
    const { state } = await open({ draft: existing() });
    await state.save();
    expect(state.saved?.renamed).toBe(false);
    state.values.name = "Invoices";
    await state.save();
    expect(state.saved?.renamed).toBe(true);
  });

  it("names a stored secret that goes with the save", async () => {
    const { state } = await open({
      draft: existing(),
      secrets: { password: "stored", changePassword: "stored", sshPassphrase: "stored" },
    });
    expect(state.dropsSecret("password")).toBe(false);
    expect(state.dropsSecret("changePassword")).toBe(true);
    expect(state.dropsSecret("sshPassphrase")).toBe(true);
    state.values.changeUser = "writer";
    expect(state.dropsSecret("changePassword")).toBe(false);
  });
});

describe("projects", () => {
  it("creates one, picks it, and shows a clash beside the name", async () => {
    const { state } = await open({}, null);
    state.projectEditor.begin("create");
    state.projectEditor.form!.name = "Ops";
    await state.projectEditor.submit();
    expect(state.values.projectId).toBe("prj_3");
    state.projectEditor.begin("create");
    state.projectEditor.form!.name = "Ops";
    await state.projectEditor.submit();
    expect(state.fields.of("projectName")).toMatch(/exists/);
    expect(state.projectEditor.form).not.toBeNull();
  });
});

describe("leaving a field", () => {
  it("shows its problem at once, or when the pointer that left it is up", async () => {
    const { state } = await open();
    state.fields.leave("host");
    expect(state.fields.of("host")).not.toBeNull();
    state.fields.pressed();
    state.fields.leave("name");
    expect(state.fields.of("name")).toBeNull();
    state.fields.released();
    expect(state.fields.of("name")).not.toBeNull();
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
    expect(state.secrets.inputs.password.text).toBe(SECRET);
    state.dispose();
    expect(state.secrets.inputs.password.text).toBe("");
  });

  it("closes while the connection loads, and when it could not be opened", async () => {
    const failed = await open({ loadError: { code: "NOT_FOUND", message: "It is gone." } });
    expect(failed.state.unsaved).toBe(false);
    expect(failed.state.requestClose()).toBe(true);
    expect(failed.state.closeAsk).toBe(false);
    const loading = failed.state.load();
    expect(failed.state.phase).toBe("loading");
    expect(failed.state.requestClose()).toBe(true);
    await loading;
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

describe("the choice to connect unencrypted", () => {
  const KEY = `SHA256:${"a".repeat(43)}`;
  const OTHER_KEY = `SHA256:${"b".repeat(43)}`;

  function unencrypted(hostKey: string | null) {
    const draft = existing();
    if (draft.endpoint.kind !== "postgres") throw new Error("unexpected");
    draft.endpoint.server.tls = { kind: "unencrypted" };
    draft.endpoint.server.ssh = {
      host: "jump.example.test",
      port: 22,
      user: "me",
      hostKey,
      auth: { kind: "agent" },
    };
    return draft;
  }

  const encryptionOf = (request: { draft: ReturnType<typeof existing> } | undefined) => {
    const endpoint = request?.draft.endpoint;
    return endpoint && endpoint.kind !== "sqlite" ? endpoint.server.tls.kind : null;
  };

  it("is not sent for another server, also when the form had no time to take it back", async () => {
    const { state, transport } = await open({ draft: unencrypted(KEY) });
    await state.check();
    expect(encryptionOf(sent(transport.requests, "checkDraft").at(-1))).toBe("unencrypted");
    state.values.port = "05432";
    await state.check();
    expect(encryptionOf(sent(transport.requests, "checkDraft").at(-1))).toBe("unencrypted");
    state.values.host = "other.example.test";
    await state.check();
    expect(encryptionOf(sent(transport.requests, "checkDraft").at(-1))).toBe("verify");
  });

  function asking(hostKey: string | null): CheckReport {
    return passedReport({
      outcome: "needsHostKey",
      steps: [{ step: "sshHostKey", status: "needsConfirmation", message: "Compare the key." }],
      hostKey: { algorithm: "ssh-ed25519", fingerprint: OTHER_KEY, pinnedFingerprint: hostKey },
      server: null,
      identity: "notChecked",
      agentAccess: { kind: "notChecked" },
    });
  }

  it("ends with the SSH host key it was made for, and outlives the first one", async () => {
    for (const [before, after] of [
      [KEY, "verify"],
      [null, "unencrypted"],
    ] as const) {
      const { state, transport } = await open({
        draft: unencrypted(before),
        reports: [asking(before), passedReport()],
      });
      await state.check();
      state.checkSession.keyChangeConfirmed = true;
      await state.acceptHostKey();
      const checks = sent(transport.requests, "checkDraft");
      expect(checks).toHaveLength(2);
      expect(encryptionOf(checks.at(-1))).toBe(after);
      expect(state.encryptionReset).toBe(after === "verify");
    }
  });
});
