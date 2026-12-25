import { describe, expect, it } from "vitest";
import { FINGERPRINT } from "../testing/setup-memory";
import { SECRET, existing, fill, focusAsked, open, sent } from "../testing/setup-harness";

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
    expect(state.secrets.inputs.password.change).toBe("set");
    state.typeSecret("password", "");
    expect(state.secrets.inputs.password.change).toBe("keep");
  });

  it("lets the service decide that a stored password no longer fits, and puts its words beside the field", async () => {
    const { state, transport } = await open({
      draft: existing(),
      secrets: { password: "stored", sshPassphrase: "notSet" },
      refuseKeep: { password: true },
    });
    state.values.host = "other.example.test";
    // The window does not guess. Nothing blocks until the service has answered.
    expect(state.fields.all["password"]).toBeUndefined();
    await state.save();
    expect(sent(transport.requests, "saveDraft")).toHaveLength(1);
    expect(state.saved).toBeNull();
    expect(state.saveError).toBeNull();
    expect(state.fields.of("password")).toMatch(/Enter the password again/);
    expect(state.secrets.inputs.password.change).toBe("set");
    expect(focusAsked(state.fields.focusFirst)).toBe(true);
    // Typing the password goes on from there, and the old refusal does not block.
    state.typeSecret("password", SECRET);
    expect(state.fields.of("password")).toBeNull();
    await state.check();
    expect(state.checkSession.report).not.toBeNull();
  });

  it("asks the service again after a refusal, so changing the host back is enough", async () => {
    const { state } = await open({
      draft: existing(),
      secrets: { password: "stored", sshPassphrase: "notSet" },
      refuseKeep: { password: true },
    });
    await state.check();
    expect(state.fields.of("password")).not.toBeNull();
    state.chooseSecretOption("password", "keep");
    await state.check();
    // Still refused: the same answer, not a stale one, and no other check ran in between.
    expect(state.checkSession.error).toBeNull();
    expect(state.fields.of("password")).not.toBeNull();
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
    expect(state.fields.of("sshPassphrase")).toMatch(/passphrase again/);
  });

  it("puts a refused password for changes beside its own field, and leaves the other alone", async () => {
    const draft = existing();
    if (draft.endpoint.kind !== "postgres") throw new Error("unexpected");
    draft.endpoint.server.changeUser = "writer";
    const { state, transport } = await open({
      draft,
      secrets: { password: "stored", changePassword: "stored" },
      refuseKeep: { changePassword: true },
    });
    state.values.changeUser = "another-writer";
    await state.save();
    expect(state.fields.of("changePassword")).toMatch(/account for changes again/);
    expect(state.fields.of("password")).toBeNull();
    state.typeSecret("changePassword", SECRET);
    await state.save();
    expect(state.saved).not.toBeNull();
    expect(sent(transport.requests, "saveDraft").at(-1)?.secrets).toEqual({
      password: { kind: "keep" },
      changePassword: { kind: "set", value: SECRET },
      sshPassphrase: { kind: "keep" },
    });
    expect(JSON.stringify(state)).not.toContain(SECRET);
  });

  it("drops the typed text after a successful save and states the new secret state", async () => {
    const { state, transport } = await open();
    fill(state);
    state.typeSecret("password", SECRET);
    await state.save();
    expect(state.saved?.created).toBe(true);
    expect(state.secrets.inputs.password).toEqual({ change: "keep", text: "" });
    expect(state.secrets.states.password).toBe("stored");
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
    expect(first.state.secrets.states.password).toBe("sessionOnly");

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
    state.typeSecret("changePassword", SECRET);
    state.dispose();
    expect(JSON.stringify(state.secrets.inputs)).not.toContain(SECRET);
  });

  it("keeps text typed while a save was running, because that was not saved", async () => {
    const { state } = await open({ delayMs: 20 });
    fill(state);
    state.typeSecret("password", SECRET);
    const saving = state.save();
    state.typeSecret("password", `${SECRET}-longer`);
    await saving;
    expect(state.secrets.inputs.password.text).toBe(`${SECRET}-longer`);
    expect(state.dirty).toBe(true);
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
