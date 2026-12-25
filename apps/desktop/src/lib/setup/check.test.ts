import { describe, expect, it } from "vitest";
import { TOKEN, passedReport } from "../testing/setup-memory";
import { existing, fill, focusAsked, open, sent } from "../testing/setup-harness";
import { newRestrictedRow } from "./form";

describe("the environment", () => {
  it("makes an earlier check old, because the rights an account needs depend on it", async () => {
    const { state } = await open();
    fill(state);
    await state.check();
    expect(state.reportFresh).toBe(true);
    state.values.environment = "production";
    expect(state.reportFresh).toBe(false);
    expect(state.checkNote.text).toMatch(/changed the settings/);
    state.values.environment = "local";
    expect(state.reportFresh).toBe(true);
    state.values.name = "Another name";
    expect(state.reportFresh).toBe(true);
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
    expect(state.unsaved).toBe(true);
  });

  it("is clean after a save when nothing changed in between", async () => {
    const { state } = await open();
    fill(state);
    await state.save();
    expect(state.unsaved).toBe(false);
  });

  it("gives a report to the values it was made for and shows it out of date once they change", async () => {
    const { state } = await open({ delayMs: 20 });
    fill(state);
    const checking = state.check();
    state.values.database = "changed_while_checking";
    await checking;
    expect(state.checkSession.report).not.toBeNull();
    expect(state.reportFresh).toBe(false);
    expect(state.freshReport).toBeNull();
    state.values.database = "billing";
    expect(state.reportFresh).toBe(true);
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
    state.checkSession.differentChoice = "decline";
    expect(state.saveBlocker).toMatch(/chose not/);
    state.checkSession.differentChoice = "use";
    expect(state.saveBlocker).toBeNull();
    await state.save();
    // The save carries what the report named, not a bare yes.
    expect(sent(transport.requests, "saveDraft")[0]?.acceptDatabase).toBe(TOKEN);
  });

  it("is settled once saved: the old report does not ask again", async () => {
    const { state, transport } = await open({ reports: [different] });
    fill(state);
    await state.check();
    state.checkSession.differentChoice = "use";
    await state.save();
    expect(state.saved).not.toBeNull();
    expect(state.saveBlocker).toBeNull();
    expect(state.checkSession.report).toBeNull();
    expect(state.checkSession.differentChoice).toBeNull();
    state.values.name = "Billing 2";
    await state.save();
    expect(sent(transport.requests, "saveDraft")[1]?.acceptDatabase).toBeNull();
  });

  it("keeps the report after a save that accepted nothing", async () => {
    const { state } = await open();
    fill(state);
    await state.check();
    await state.save();
    expect(state.checkSession.report).not.toBeNull();
    expect(state.reportFresh).toBe(true);
  });

  it("never sends the acceptance when the report is out of date", async () => {
    const { state, transport } = await open({ reports: [different] });
    fill(state);
    await state.check();
    state.checkSession.differentChoice = "use";
    state.values.database = "other";
    expect(state.reportFresh).toBe(false);
    await state.save();
    expect(sent(transport.requests, "saveDraft")[0]?.acceptDatabase).toBeNull();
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
    state.typeSecret("password", "typed");
    await state.check();
    await state.save();
    expect(state.secrets.inputs.password).toEqual({ change: "keep", text: "" });
    expect(state.checkNote.text).toBe("These settings were checked. Mirno connected.");
    state.values.host = "elsewhere.example.test";
    expect(state.checkNote.checked).toBe(false);
  });

  it("does not say so after a save of something that was not checked", async () => {
    const { state } = await open();
    fill(state);
    await state.check();
    state.typeSecret("password", "typed later");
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
    expect(state.fields.attempted).toBe(true);
    expect(focusAsked(state.fields.focusFirst)).toBe(true);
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
