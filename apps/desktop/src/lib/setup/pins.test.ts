import type { CheckReport } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { FINGERPRINT, OTHER_FINGERPRINT, passedReport } from "../testing/setup-memory";
import { existing, open, sent } from "../testing/setup-harness";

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
    expect(state.pins.key).toBe("");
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
    expect(state.pins.key).toBe(FINGERPRINT);
    state.checkSession.keyChangeConfirmed = true;
    await state.acceptHostKey();
    expect(state.pins.key).toBe(OTHER_FINGERPRINT);
  });

  it("keeps the pinned key for its host and port when the host is changed and changed back", async () => {
    const { state, transport } = await ssh([passedReport(), changed], FINGERPRINT);
    expect(state.pins.key).toBe(FINGERPRINT);
    state.values.sshHost = "other.example.test";
    expect(state.pins.key).toBe("");
    expect(state.pins.dropped).toBe(true);
    state.values.sshHost = "jump.example.test";
    expect(state.pins.key).toBe(FINGERPRINT);
    expect(state.pins.dropped).toBe(false);
    await state.check();
    const first = sent(transport.requests, "checkDraft")[0]?.draft.endpoint;
    expect(first?.kind === "postgres" && first.server.ssh?.hostKey).toBe(FINGERPRINT);
  });

  it("remembers a key accepted for another host and port", async () => {
    const { state } = await ssh([needsKey, passedReport()], OTHER_FINGERPRINT);
    state.values.sshHost = "second.example.test";
    await state.check();
    await state.acceptHostKey();
    expect(state.pins.key).toBe(FINGERPRINT);
    state.values.sshHost = "jump.example.test";
    expect(state.pins.key).toBe(OTHER_FINGERPRINT);
    state.values.sshHost = "second.example.test";
    expect(state.pins.key).toBe(FINGERPRINT);
  });

  it("warns about a changed key even when the service saw no pin, as long as the form knows one", async () => {
    // The service answers as if the key were new. The form pinned one for this host and port.
    const { state } = await ssh([needsKey], FINGERPRINT);
    await state.check();
    const finding = state.freshReport!.hostKey!;
    expect(state.pins.changedFrom(finding)).toBe(
      FINGERPRINT === finding.fingerprint ? null : FINGERPRINT,
    );
  });

  it("takes the service's pinned fingerprint as the warning", async () => {
    const { state } = await ssh([changed], null);
    await state.check();
    expect(state.pins.changedFrom(state.freshReport!.hostKey!)).toBe(FINGERPRINT);
    await state.acceptHostKey();
    expect(state.pins.key).toBe("");
  });

  it("is dirty after a key was accepted", async () => {
    const { state } = await ssh([needsKey, passedReport()]);
    expect(state.unsaved).toBe(false);
    await state.check();
    await state.acceptHostKey();
    expect(state.unsaved).toBe(true);
  });
});
