import type { CheckReport, ConnectionDraft } from "@mirno/contracts";
import { afterEach, describe, expect, it, vi } from "vitest";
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
  await page.getByLabelText("User name", { exact: true }).fill("reader");
  await page.getByLabelText("Environment").selectOptions("local");
}

afterEach(() => {
  localStorage.clear();
  sessionStorage.clear();
});

describe("the setup form", () => {
  it("fills in the form from a pasted URL, and keeps the password out of the host", async () => {
    await mountSetup({ draft: newDraft("prj_mine") });
    const host = page.getByLabelText("Host");
    await host.click();
    const paste = (text: string) => {
      const data = new DataTransfer();
      data.setData("text", text);
      host
        .element()
        .dispatchEvent(
          new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }),
        );
    };
    paste(`mysql://reader:${SECRET}@db.example.test/billing`);
    await expect.element(host).toHaveValue("db.example.test");
    await expect.element(page.getByLabelText("Port")).toHaveValue("3306");
    await expect.element(page.getByLabelText("Database")).toHaveValue("billing");
    await expect.element(page.getByLabelText("User name", { exact: true })).toHaveValue("reader");
    const password = page.getByRole("group", { name: "Password" }).element();
    expect(password.querySelector("input")?.value).toBe(SECRET);
    expect(document.body.textContent).not.toContain(SECRET);

    paste(`redis://reader:${SECRET}@db.example.test`);
    await expect.element(page.getByText(/URLs that start with postgres/).first()).toBeVisible();
    await expect.element(host).toHaveValue("db.example.test");
  });

  it("takes a URL that was typed or dropped as the host", async () => {
    await mountSetup({ draft: newDraft("prj_mine") });
    const host = page.getByLabelText("Host");
    await host.fill(`postgres://reader:${SECRET}@db.example.test/billing`);
    await userEvent.tab();
    await expect.element(host).toHaveValue("db.example.test");
    await host.fill(`postgres://reader:${SECRET}#@db.example.test/billing`);
    await userEvent.tab();
    await expect.element(host).toHaveValue("");
    await expect.element(page.getByText(/could not be read/).first()).toBeVisible();
  });

  it("shows that it was saved, also when Save is pressed far down", async () => {
    await mountSetup();
    await fillServer();
    const form = document.querySelector<HTMLElement>(".scroll")!;
    // The window has a fixed height; the test page grows with its content.
    form.parentElement!.style.height = "500px";
    form.scrollTo({ top: form.scrollHeight });
    expect(form.scrollTop).toBeGreaterThan(0);
    await page.getByRole("button", { name: "Add connection" }).click();
    await expect.element(page.getByText("Added Billing")).toBeVisible();
    await vi.waitFor(() => expect(form.scrollTop).toBe(0));
  });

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

  it("moves to the encryption choice when that is the only problem", async () => {
    await mountSetup();
    await fillServer();
    await page.getByLabelText("Host").fill("localhost");
    await page.getByRole("radio", { name: /No encryption/ }).click();
    await page.getByLabelText("Host").fill("db.example.test");
    await page.getByRole("button", { name: "Add connection" }).click();
    const chosen = page.getByRole("radio", { name: /No encryption/ }).element();
    await vi.waitFor(() => expect(document.activeElement).toBe(chosen));
    expect(chosen.closest("[role=radiogroup]")?.getAttribute("aria-invalid")).toBe("true");
  });

  it("does not take the focus from someone who types while a check runs", async () => {
    await mountSetup({ delayMs: 80 });
    await fillServer();
    const start = page.getByRole("button", { name: "Check connection" });
    await start.click();
    const name = page.getByLabelText("Name");
    await name.click();
    const results = page.getByRole("region", { name: "Connected" });
    await expect.element(results).toBeVisible();
    expect(document.activeElement).toBe(name.element());
    await page.getByRole("button", { name: "Check connection" }).click();
    await vi.waitFor(() => expect(document.activeElement).toBe(results.element()));
  });

  it("says what failed, what a save did, and which stored secret goes with it", async () => {
    await mountSetup({
      draft: saved(),
      secrets: { changePassword: "stored", sshPassphrase: "stored" },
      removeError: { code: "PERMISSION_DENIED", message: "The removal was not confirmed." },
    });
    await expect.element(page.getByText(/saved password for changes is removed/)).toBeVisible();
    await expect.element(page.getByText(/saved key passphrase is removed/)).toBeVisible();
    await page.getByRole("button", { name: /Remove connection/ }).click();
    await expect.element(page.getByText("The connection was not removed")).toBeVisible();
    expect(document.body.textContent).not.toContain("It was not saved");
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

  it("does not offer a reload for a taken name, and puts the message beside the name", async () => {
    await mountSetup({
      draft: saved(),
      saveErrors: [
        { code: "NAME_TAKEN", message: "This project already has a connection called Other." },
      ],
    });
    await page.getByLabelText("Name").fill("Other");
    await page.getByRole("button", { name: "Save changes" }).click();
    await expect.element(page.getByText("The name is taken")).toBeVisible();
    expect(
      page.getByRole("button", { name: /Discard my input and reload/ }).elements(),
    ).toHaveLength(0);
    await expect.element(page.getByLabelText("Name")).toHaveAttribute("aria-invalid", "true");
    await expect.element(page.getByLabelText("Name")).toHaveFocus();
  });

  it("asks for a stored password again beside the field when the service says so", async () => {
    await mountSetup({
      draft: saved(),
      secrets: { password: "stored", sshPassphrase: "notSet" },
      refuseKeep: { password: true },
    });
    await page.getByLabelText("Host").fill("other.example.test");
    await page.getByRole("button", { name: "Check connection" }).click();
    await expect
      .element(page.getByRole("group", { name: "Password" }).getByText(/Enter the password again/))
      .toBeVisible();
    await expect.element(page.getByLabelText("New password")).toHaveFocus();
  });

  it("asks for the password for changes only when there is an account for them", async () => {
    const { transport } = await mountSetup();
    await fillServer();
    const user = page.getByLabelText("User name for changes (optional)");
    const secret = page.getByLabelText("Password for changes (optional)");
    expect(secret.elements()).toHaveLength(0);
    await user.fill("reader");
    await userEvent.tab();
    await expect.element(page.getByText(/Use another account than the one that/)).toBeVisible();
    await user.fill("writer");
    await secret.fill(SECRET);
    await page.getByRole("button", { name: "Add connection" }).click();
    await expect.element(page.getByText(/Saved Billing/)).toBeVisible();
    const save = transport.requests.find((r) => r.kind === "saveDraft");
    if (save?.kind !== "saveDraft" || save.draft.endpoint.kind !== "postgres") {
      throw new Error("unexpected");
    }
    expect(save.draft.endpoint.server.changeUser).toBe("writer");
    expect(save.secrets.changePassword).toEqual({ kind: "set", value: SECRET });
    expect(save.secrets.password).toEqual({ kind: "keep" });
    expect(document.body.innerHTML).not.toContain(SECRET);
  });

  it("offers no account for changes for a file, chosen with the first click", async () => {
    await mountSetup();
    // Leaving the empty name shows a message above the engine, which must not move the click away.
    await expect.element(page.getByLabelText("Name")).toHaveFocus();
    const heading = page.getByRole("heading", { name: "Account for changes" });
    await expect.element(heading).toBeVisible();
    await page.getByRole("radio", { name: "MySQL" }).click();
    await expect.element(heading).toBeVisible();
    await page.getByRole("radio", { name: "SQLite" }).click();
    await expect.element(heading).not.toBeInTheDocument();
  });

  it("shows field problems beside the field and does not send", async () => {
    const { transport } = await mountSetup();
    await page.getByRole("button", { name: "Check connection" }).click();
    await expect.element(page.getByText(/Enter a name/i).first()).toBeVisible();
    expect(transport.requests.some((r) => r.kind === "checkDraft")).toBe(false);
  });
});

describe("the check", () => {
  it("opens the script for changes when the account for them does not fit", async () => {
    const report = passedReport({
      changeScript: { kind: "script", sql: "CREATE ROLE writer;", notes: [] },
    });
    report.steps.push({
      step: "changeAccount",
      status: "warning",
      message: "Changes will not work with this account. It owns objects.",
    });
    await mountSetup({ draft: saved(), reports: [report] });
    await page.getByRole("button", { name: "Check connection" }).click();
    await expect.element(page.getByText(/It owns objects/)).toBeVisible();
    await expect
      .element(page.getByRole("textbox", { name: "SQL script for an account for changes" }))
      .toHaveValue("CREATE ROLE writer;");
  });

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

describe("what the footer says about the check", () => {
  it("says it plainly before a check, after one, and after an edit, also for a saved connection", async () => {
    await mountSetup({ draft: saved() });
    const footer = page.getByRole("contentinfo");
    await expect.element(footer.getByText("These settings have not been checked.")).toBeVisible();
    await page.getByRole("button", { name: "Check connection" }).click();
    await expect
      .element(footer.getByText(/These settings were checked\. Mirno connected/))
      .toBeVisible();
    await userEvent.type(page.getByLabelText("Host"), "x");
    await expect
      .element(footer.getByText(/You changed the settings after the last check/))
      .toBeVisible();
  });

  it("still lets a save go ahead without a check", async () => {
    const { transport } = await mountSetup();
    await fillServer();
    await page.getByRole("button", { name: "Add connection" }).click();
    await expect.element(page.getByText(/Saved Billing/)).toBeVisible();
    expect(transport.requests.some((r) => r.kind === "saveDraft")).toBe(true);
  });

  it("names a connection that could not read its tables instead of claiming it did", async () => {
    await mountSetup({
      reports: [
        passedReport({
          steps: [
            { step: "connect", status: "passed", message: "Connected." },
            {
              step: "catalog",
              status: "warning",
              message: "The table definitions could not be read. Permission denied.",
            },
          ],
        }),
      ],
    });
    await fillServer();
    await page.getByRole("button", { name: "Check connection" }).click();
    await expect.element(page.getByText("Connected, but the tables were not read")).toBeVisible();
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

  it("closes the window from the question, once, without asking again, and keeps the password until then", async () => {
    const close = vi.spyOn(window, "close").mockImplementation(() => undefined);
    await mountSetup();
    await page.getByLabelText("Name").fill("Half done");
    await page.getByLabelText("Password (optional)").fill(SECRET);
    await page.getByRole("button", { name: "Cancel" }).click();
    await expect.element(page.getByRole("alertdialog")).toBeVisible();
    expect(close).not.toHaveBeenCalled();
    // The window is still open, so the password is still there if the person changes their mind.
    expect(document.querySelector<HTMLInputElement>('input[type="password"]')?.value).toBe(SECRET);
    await page.getByRole("button", { name: "Close and drop my input" }).click();
    expect(close).toHaveBeenCalledTimes(1);
    close.mockRestore();
  });

  it("closes a clean window straight away with Cancel", async () => {
    const close = vi.spyOn(window, "close").mockImplementation(() => undefined);
    await mountSetup();
    await page.getByRole("button", { name: "Cancel" }).click();
    expect(close).toHaveBeenCalledTimes(1);
    close.mockRestore();
  });

  it("asks the browser to prompt on leaving only while input is unsaved", async () => {
    await mountSetup();
    const clean = new Event("beforeunload", { cancelable: true });
    window.dispatchEvent(clean);
    expect(clean.defaultPrevented).toBe(false);
    await page.getByLabelText("Name").fill("Half done");
    const dirty = new Event("beforeunload", { cancelable: true });
    window.dispatchEvent(dirty);
    expect(dirty.defaultPrevented).toBe(true);
  });

  it("says the service is not reachable when loading fails", async () => {
    await mountSetup({ loadError: { code: "DISCONNECTED", message: "Not connected." } });
    await expect.element(page.getByText("Not connected.")).toBeVisible();
  });
});
