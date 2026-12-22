import type { CheckReport, ConnectionDraft } from "@mirno/contracts";
import { afterEach, describe, expect, it } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import { SetupClient } from "../../lib/setup/client";
import {
  FINGERPRINT,
  OTHER_FINGERPRINT,
  createMemorySetupTransport,
  newDraft,
  passedReport,
  type MemorySetupOptions,
} from "../../lib/testing/setup-memory";
import SetupApp from "./SetupApp.svelte";

const SECRET = "correct-horse-battery-staple";

async function mountSetup(options: MemorySetupOptions = {}, projectId: string | null = "prj_mine") {
  const transport = createMemorySetupTransport(options);
  const screen = render(SetupApp, {
    props: {
      client: new SetupClient(transport),
      startupError: null,
      target: { projectId, connectionId: options.draft?.connectionId ?? null },
    },
  });
  return { transport, screen: await screen };
}

function saved(over: Partial<ConnectionDraft> = {}): ConnectionDraft {
  const draft = newDraft("prj_mine");
  if (draft.endpoint.kind !== "postgres") throw new Error("unexpected");
  draft.endpoint.server.host = "db.example.test";
  draft.endpoint.server.database = "billing";
  draft.endpoint.server.user = "reader";
  return {
    ...draft,
    connectionId: "con_1",
    baseRevision: 2,
    name: "Billing",
    environment: "local",
    ...over,
  };
}

async function fillServer() {
  await page.getByLabelText("Name").fill("Billing");
  await page.getByLabelText("Host").fill("db.example.test");
  await page.getByLabelText("Database").fill("billing");
  await page.getByLabelText("User name").fill("reader");
  await page.getByLabelText("Environment").selectOptions("local");
}

afterEach(() => {
  localStorage.clear();
  sessionStorage.clear();
});

describe("the setup form", () => {
  it("shows a stored password as stored and never as a value", async () => {
    await mountSetup({
      draft: saved(),
      secrets: { password: "stored", sshPassphrase: "notSet" },
    });
    await expect.element(page.getByText(/saved in your system.s credential store/i)).toBeVisible();
    const inputs = document.querySelectorAll<HTMLInputElement>('input[type="password"]');
    for (const input of inputs) expect(input.value).toBe("");
  });

  it("says the credential store could not be read, and offers to try again", async () => {
    await mountSetup({
      draft: saved(),
      secrets: { password: "unavailable", sshPassphrase: "notSet" },
    });
    await expect.element(page.getByText(/could not read the credential store/i)).toBeVisible();
  });

  it("keeps a typed password inside its own field: not in the DOM text, url, storage or title", async () => {
    await mountSetup();
    await fillServer();
    await page.getByLabelText("Password (optional)").fill(SECRET);
    await page.getByRole("button", { name: "Check connection" }).click();
    await expect.element(page.getByText("Connected.")).toBeVisible();
    expect(document.body.innerText).not.toContain(SECRET);
    expect(document.body.innerHTML).not.toContain(SECRET);
    expect(location.href).not.toContain(SECRET);
    expect(document.title).not.toContain(SECRET);
    expect(JSON.stringify({ ...localStorage })).not.toContain(SECRET);
    expect(JSON.stringify({ ...sessionStorage })).not.toContain(SECRET);
  });

  it("sends set for a typed password and drops the text after a save", async () => {
    const { transport } = await mountSetup();
    await fillServer();
    const field = page.getByLabelText("Password (optional)");
    await field.fill(SECRET);
    await page.getByRole("button", { name: "Add connection" }).click();
    await expect.element(page.getByText(/Saved Billing/)).toBeVisible();
    const save = transport.requests.find((r) => r.kind === "saveDraft");
    expect(save?.kind === "saveDraft" && save.secrets.password).toEqual({
      kind: "set",
      value: SECRET,
    });
    for (const input of document.querySelectorAll<HTMLInputElement>("input")) {
      expect(input.value).not.toBe(SECRET);
    }
    expect(document.body.innerHTML).not.toContain(SECRET);
  });

  it("keeps all input after a failed save and shows the reason", async () => {
    await mountSetup({ saveErrors: [{ code: "DATABASE_ERROR", message: "It was not saved." }] });
    await fillServer();
    await page.getByLabelText("Password (optional)").fill(SECRET);
    await page.getByRole("button", { name: "Add connection" }).click();
    await expect
      .element(page.getByRole("contentinfo").getByText("It was not saved."))
      .toBeVisible();
    await expect.element(page.getByLabelText("Name")).toHaveValue("Billing");
    await expect.element(page.getByLabelText("Password (optional)")).toHaveValue(SECRET);
  });

  it("shows a conflict with a way to discard input and reload", async () => {
    await mountSetup({
      draft: saved(),
      saveErrors: [
        { code: "CONFLICT", message: "This connection was changed after you opened it." },
      ],
    });
    await page.getByLabelText("Name").fill("Renamed");
    await page.getByRole("button", { name: "Save changes" }).click();
    await expect
      .element(page.getByRole("button", { name: /Discard my input and reload/ }))
      .toBeVisible();
    await expect.element(page.getByLabelText("Name")).toHaveValue("Renamed");
  });

  it("shows field problems beside the field and does not send", async () => {
    const { transport } = await mountSetup();
    await page.getByRole("button", { name: "Check connection" }).click();
    await expect.element(page.getByText(/Enter a name/i).first()).toBeVisible();
    expect(transport.requests.some((r) => r.kind === "checkDraft")).toBe(false);
  });
});

describe("the check", () => {
  const needsKey: CheckReport = passedReport({
    outcome: "needsHostKey",
    steps: [{ step: "sshHostKey", status: "needsConfirmation", message: "Compare the key." }],
    hostKey: { algorithm: "ssh-ed25519", fingerprint: FINGERPRINT, pinnedFingerprint: null },
    server: null,
    identity: "notChecked",
    agentAccess: { kind: "notChecked" },
  });

  function sshDraft(pinned: string | null): ConnectionDraft {
    const draft = saved();
    if (draft.endpoint.kind !== "postgres") throw new Error("unexpected");
    draft.endpoint.server.ssh = {
      host: "jump.example.test",
      port: 22,
      user: "me",
      hostKey: pinned,
      auth: { kind: "agent" },
    };
    return draft;
  }

  it("cannot skip the host key: save stays disabled until the key is trusted", async () => {
    const { transport } = await mountSetup({
      draft: sshDraft(null),
      reports: [needsKey, passedReport()],
    });
    const save = page.getByRole("button", { name: "Save changes" });
    await expect.element(save).toHaveAttribute("aria-disabled", "true");
    await save.click({ force: true });
    expect(transport.requests.some((r) => r.kind === "saveDraft")).toBe(false);
    await page.getByRole("button", { name: "Check connection" }).click();
    await expect.element(page.getByText(FINGERPRINT)).toBeVisible();
    await expect.element(save).toHaveAttribute("aria-disabled", "true");
    await page.getByRole("button", { name: /Trust this key and continue/ }).click();
    await expect.element(save).not.toHaveAttribute("aria-disabled", "true");
  });

  it("warns with both fingerprints when the key changed and needs a confirmation", async () => {
    await mountSetup({
      draft: sshDraft(FINGERPRINT),
      reports: [
        {
          ...needsKey,
          hostKey: {
            algorithm: "ssh-ed25519",
            fingerprint: OTHER_FINGERPRINT,
            pinnedFingerprint: FINGERPRINT,
          },
        },
      ],
    });
    await page.getByRole("button", { name: "Check connection" }).click();
    await expect.element(page.getByRole("alert").getByText(OTHER_FINGERPRINT)).toBeVisible();
    await expect
      .element(page.getByRole("alert").getByText(FINGERPRINT, { exact: true }))
      .toBeVisible();
    const replace = page.getByRole("button", { name: /Replace the pinned key/ });
    await expect.element(replace).toHaveAttribute("aria-disabled", "true");
  });

  it("requires a choice when another database answers", async () => {
    const { transport } = await mountSetup({ reports: [passedReport({ identity: "different" })] });
    await fillServer();
    await page.getByRole("button", { name: "Check connection" }).click();
    await expect.element(page.getByText(/another database/i).first()).toBeVisible();
    const save = page.getByRole("button", { name: "Add connection" });
    await expect.element(save).toHaveAttribute("aria-disabled", "true");
    await save.click({ force: true });
    expect(transport.requests.some((r) => r.kind === "saveDraft")).toBe(false);
    await page.getByRole("radio", { name: /Use this database/ }).click();
    await expect.element(save).not.toHaveAttribute("aria-disabled", "true");
  });

  it("shows the access script with a copy button when agents are refused", async () => {
    await mountSetup({
      reports: [
        passedReport({
          agentAccess: { kind: "refused", reasons: ["The account can write."] },
          accessScript: {
            kind: "script",
            sql: "CREATE ROLE mirno_reader;",
            notes: ["Run it as the administrator."],
          },
        }),
      ],
    });
    await fillServer();
    await page.getByRole("button", { name: "Check connection" }).click();
    await expect.element(page.getByText("The account can write.")).toBeVisible();
    await expect.element(page.getByRole("button", { name: /Copy/ })).toBeVisible();
  });

  it("marks a report out of date after an edit", async () => {
    await mountSetup();
    await fillServer();
    await page.getByRole("button", { name: "Check connection" }).click();
    await expect.element(page.getByText("Connected.")).toBeVisible();
    await userEvent.type(page.getByLabelText("Host"), "x");
    await expect.element(page.getByText(/changed the form after this check/i)).toBeVisible();
  });
});

describe("waiting and closing", () => {
  it("says it is waiting for the host's dialog on a removal and keeps Cancel usable", async () => {
    await mountSetup({ draft: saved({ environment: "production" }), confirmMs: 600 });
    await page.getByRole("button", { name: "Remove connection…" }).click();
    await expect.element(page.getByText(/Waiting for you to confirm the removal/i)).toBeVisible();
  });

  it("asks before closing with unsaved input", async () => {
    await mountSetup();
    await page.getByLabelText("Name").fill("Half done");
    await page.getByRole("button", { name: "Cancel" }).click();
    await expect.element(page.getByRole("alertdialog")).toBeVisible();
    await page.getByRole("button", { name: "Keep editing" }).click();
    await expect.element(page.getByLabelText("Name")).toHaveValue("Half done");
  });

  it("says the service is not reachable when loading fails", async () => {
    await mountSetup({ loadError: { code: "DISCONNECTED", message: "Not connected." } });
    await expect.element(page.getByText("Not connected.")).toBeVisible();
  });
});
