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

async function mountSetup(
  options: MemorySetupOptions = {},
  projectId: string | null = "prj_mine",
  otherDatabases = false,
) {
  const transport = createMemorySetupTransport(options);
  const screen = render(SetupApp, {
    props: {
      client: new SetupClient(transport),
      startupError: null,
      target: { projectId, connectionId: options.draft?.connectionId ?? null, otherDatabases },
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

const button = (name: string | RegExp) => page.getByRole("button", { name });
const question = (name: string) => page.getByRole("heading", { level: 1, name });

async function fillServer() {
  await page.getByLabelText("Host").fill("db.example.test");
  await page.getByLabelText("Database").fill("billing");
  await page.getByLabelText("User name", { exact: true }).fill("reader");
}

/** Fills in the first step and goes on to the second. */
async function toPurpose() {
  await fillServer();
  await button("Continue").click();
  await expect.element(question("What is this database?")).toBeVisible();
}

/** Goes on to the third step, with a local database called Billing. */
async function toAgents() {
  await toPurpose();
  await page.getByRole("radio", { name: "Local" }).click();
  await page.getByLabelText("Name", { exact: true }).fill("Billing");
  await button("Continue").click();
  await expect.element(question("What may agents do here?")).toBeVisible();
}

afterEach(() => {
  localStorage.clear();
  sessionStorage.clear();
});

describe("several databases of one server", () => {
  const databases = ["crm_dump", "shop_dump", "wiki_dump"];
  const listed = passedReport({
    steps: [
      { step: "transport", status: "warning", message: "Not encrypted. Others can read along." },
      { step: "login", status: "passed", message: "Signed in." },
      { step: "database", status: "passed", message: "Choose the databases you want." },
    ],
    server: null,
    tables: null,
    databases,
  });

  it("are picked from a list and added together", async () => {
    const { transport } = await mountSetup({
      draft: newDraft("prj_mine"),
      reports: [listed, passedReport({ databases })],
    });
    await page.getByLabelText("Host").fill("db.example.test");
    await page.getByLabelText("User name", { exact: true }).fill("reader");
    await button("Continue").click();
    const crm = page.getByRole("checkbox", { name: "crm_dump" });
    await expect.element(page.getByLabelText("Search databases")).toHaveFocus();
    await crm.click();
    await page.getByRole("checkbox", { name: "wiki_dump" }).click();
    await expect
      .element(page.getByText("2 of 3 databases chosen: crm_dump and wiki_dump"))
      .toBeVisible();
    await button("Continue").click();
    await expect.element(question("What are these databases?")).toBeVisible();
    const copies = page.getByRole("checkbox", { name: /^New copies replace these databases/ });
    await expect.element(copies).not.toBeInTheDocument();
    await page.getByRole("radio", { name: "Test copy" }).click();
    await copies.click();
    await page.getByLabelText("Name of the server").fill("Dumps");
    await button("Continue").click();
    await button("Add 2 databases").click();
    await expect.element(page.getByText("Added 2 databases")).toBeVisible();
    await expect.element(page.getByText("crm_dump and wiki_dump")).toBeVisible();
    expect(transport.requests.at(-1)).toMatchObject({
      kind: "addDatabases",
      source: { draft: { followsReplaced: true } },
      listed: databases,
    });
    // One of them can be the current one, so it is named.
    await button("Open crm_dump").click();
    expect(transport.requests.at(-1)).toEqual({
      kind: "showConnection",
      connectionId: "con_crm_dump",
    });
  });

  /** The first step with the list of databases on it, after `press`. */
  async function toList(press = "Continue") {
    await mountSetup({
      draft: newDraft("prj_mine"),
      reports: [listed, passedReport({ databases })],
    });
    await page.getByLabelText("Host").fill("db.example.test");
    await page.getByLabelText("User name", { exact: true }).fill("reader");
    await button(press).click();
    const search = page.getByLabelText("Search databases");
    await expect.element(search).toHaveFocus();
    return search;
  }

  it("are found and picked with the keyboard alone", async () => {
    const search = await toList();
    await userEvent.keyboard("wiki{Enter}");
    await expect.element(page.getByText("1 of 3 databases chosen: wiki_dump")).toBeVisible();
    // Free for the next name.
    await expect.element(search).toHaveValue("");
    await userEvent.keyboard("shop{Enter}{Enter}");
    await expect.element(question("What are these databases?")).toBeVisible();
    await expect.element(page.getByText(/^shop_dump and wiki_dump\./)).toBeVisible();
  });

  it("does not guess with Enter which of several matches is meant", async () => {
    await toList();
    await userEvent.keyboard("dump{Enter}");
    await expect.element(page.getByRole("checkbox", { name: "crm_dump" })).toHaveFocus();
    await expect.element(page.getByText("0 of 3 databases chosen")).toBeVisible();
    await page.getByLabelText("Search databases").fill("payroll");
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByText(/No database has this in its name/)).toBeVisible();
    await expect.element(page.getByText("Choose at least one database.")).not.toBeInTheDocument();
  });

  it("are shown after a test that worked, because one has to be chosen", async () => {
    await toList("Test connection");
    await expect.element(page.getByText(/This login can open 3 databases/).first()).toBeVisible();
  });

  it("are listed at once when the main window asks for them", async () => {
    await mountSetup(
      { draft: saved(), reports: [passedReport({ databases: ["billing", ...databases] })] },
      "prj_mine",
      true,
    );
    await expect.element(page.getByLabelText("Search databases")).toHaveFocus();
    const box = page.getByRole("checkbox", { name: "crm_dump" }).element().getBoundingClientRect();
    expect(box.top).toBeGreaterThanOrEqual(0);
    expect(box.bottom).toBeLessThanOrEqual(window.innerHeight);
  });

  it("say that they follow a new copy like the connection they are added to", async () => {
    await mountSetup(
      {
        draft: saved({ environment: "sandbox", followsReplaced: true }),
        reports: [passedReport({ databases: ["billing", ...databases] })],
      },
      "prj_mine",
      true,
    );
    const follows = page.getByText(/New copies replace them too/);
    await expect.element(follows).toBeVisible();
  });

  it("says what a new copy means for agents that read without asking", async () => {
    await mountSetup({ draft: saved() });
    const goesOn = page.getByText(/may read without asking go on with the new copy/);
    await expect.element(goesOn).toBeVisible();
    await page.getByRole("radio", { name: "Test copy" }).click();
    await expect.element(goesOn).not.toBeInTheDocument();
    await expect.element(page.getByText(/Access you gave when asked ends each time/)).toBeVisible();
  });

  it("can be added to a stored connection", async () => {
    const { transport } = await mountSetup({
      draft: saved(),
      sameServer: ["crm_dump"],
      reports: [passedReport({ databases: ["billing", ...databases] })],
    });
    await button("List the databases").click();
    const others = page.getByRole("region", { name: "Other databases on this server" });
    await others.getByRole("checkbox", { name: "shop_dump" }).click();
    // The label decides which rules hold there, so it is said before anything is added.
    await expect.element(others.getByText(/added as Local, like this connection/)).toBeVisible();
    await others.getByRole("button", { name: "Add 1 database" }).click();
    await expect.element(others.getByText("Added 1 database")).toBeVisible();
    // Nothing is undone by leaving now, so the button does not sound like it.
    await expect.element(button("Close")).toBeVisible();
    expect(button("Cancel").elements()).toHaveLength(0);
    await others.getByRole("button", { name: "Open shop_dump" }).click();
    expect(transport.requests.at(-1)).toEqual({
      kind: "showConnection",
      connectionId: "con_shop_dump",
    });
  });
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
    await mountSetup({ draft: saved() });
    const form = document.querySelector<HTMLElement>(".scroll")!;
    // The window has a fixed height; the test page grows with its content.
    form.parentElement!.style.height = "500px";
    form.scrollTo({ top: form.scrollHeight });
    expect(form.scrollTop).toBeGreaterThan(0);
    await button("Save changes").click();
    await expect.element(page.getByText("Saved Billing", { exact: true })).toBeVisible();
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
    await button("Continue").click();
    await expect.element(page.getByText(/^Connected\./).first()).toBeVisible();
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
    await button("Continue").click();
    const chosen = page.getByRole("radio", { name: /No encryption/ }).element();
    await vi.waitFor(() => expect(document.activeElement).toBe(chosen));
    expect(chosen.closest("[role=radiogroup]")?.getAttribute("aria-invalid")).toBe("true");
  });

  it("connects unencrypted to a server elsewhere only when that is chosen", async () => {
    const { transport } = await mountSetup({ draft: saved() });
    const unencrypted = page.getByRole("radio", { name: /Unencrypted, over the network/ });
    await expect.element(unencrypted).not.toBeChecked();
    await unencrypted.click();
    await button("Test connection").click();
    await expect.element(page.getByText("Connected.")).toBeVisible();
    const sent = transport.requests.filter((r) => r.kind === "checkDraft").at(-1);
    expect(sent).toMatchObject({
      draft: { endpoint: { server: { tls: { kind: "unencrypted" } } } },
    });
  });

  it("takes the choice to connect unencrypted back when the form leads to another server", async () => {
    const draft = saved();
    if (draft.endpoint.kind !== "postgres") throw new Error("unexpected");
    draft.endpoint.server.tls = { kind: "unencrypted" };
    await mountSetup({ draft });
    const unencrypted = page.getByRole("radio", { name: /Unencrypted, over the network/ });
    const verified = page.getByRole("radio", { name: /Verify the server's certificate/ });
    // What was saved stays, also when only the account changes.
    await page.getByLabelText("User name", { exact: true }).fill("someone");
    await expect.element(unencrypted).toBeChecked();
    const changes = [
      () => page.getByLabelText("Host", { exact: true }).fill("other.example.test"),
      () => page.getByLabelText("Port", { exact: true }).fill("5433"),
      () => page.getByRole("checkbox", { name: /Connect through an SSH tunnel/ }).click(),
      () => page.getByRole("checkbox", { name: /Connect through an SSH tunnel/ }).click(),
    ];
    for (const change of changes) {
      await change();
      await expect.element(verified).toBeChecked();
      await expect.element(page.getByText(/the way to it changed/)).toBeVisible();
      await unencrypted.click();
      await expect.element(unencrypted).toBeChecked();
      expect(page.getByText(/the way to it changed/).elements()).toHaveLength(0);
    }
  });

  it("offers the script and no new accounts where MySQL passwords could be read", async () => {
    const draft = saved();
    if (draft.endpoint.kind !== "postgres") throw new Error("unexpected");
    const { server } = draft.endpoint;
    draft.endpoint = {
      kind: "mysql",
      server: { ...server, port: 3306, tls: { kind: "unencrypted" } },
    };
    const refused = passedReport({
      agentAccess: { kind: "refused", reasons: ["The account can write."] },
      accountCreation: { kind: "possible" },
    });
    await mountSetup({ draft, reports: [refused] });
    await button("Test connection").click();
    await expect.element(page.getByText(/would cross the network readable/)).toBeVisible();
    expect(page.getByRole("checkbox", { name: /Create them/ }).elements()).toHaveLength(0);
  });

  it("does not take the focus from someone who types while a check runs", async () => {
    await mountSetup({ draft: saved(), delayMs: 80 });
    const start = page.getByRole("button", { name: "Test connection" });
    await start.click();
    const name = page.getByLabelText("Name");
    await name.click();
    const results = page.getByRole("region", { name: "Connected" });
    await expect.element(results).toBeVisible();
    expect(document.activeElement).toBe(name.element());
    await page.getByRole("button", { name: "Test connection" }).click();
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
    await page.getByLabelText("Password (optional)").fill(SECRET);
    await toAgents();
    await button("Add connection").click();
    await expect.element(page.getByText("Added Billing")).toBeVisible();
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
    await mountSetup({
      draft: saved(),
      saveErrors: [{ code: "DATABASE_ERROR", message: "It was not saved." }],
    });
    await page.getByLabelText("Password (optional)").fill(SECRET);
    await button("Save changes").click();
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
    await page.getByRole("button", { name: "Test connection" }).click();
    await expect
      .element(page.getByRole("group", { name: "Password" }).getByText(/Enter the password again/))
      .toBeVisible();
    await expect.element(page.getByLabelText("New password")).toHaveFocus();
  });

  it("asks for the password for changes only when there is an account for them", async () => {
    const { transport } = await mountSetup({ draft: saved() });
    const user = page.getByLabelText("User name for changes (optional)");
    const secret = page.getByLabelText("Password for changes (optional)");
    expect(secret.elements()).toHaveLength(0);
    await user.fill("reader");
    await userEvent.tab();
    await expect.element(page.getByText(/Use another account than the one that/)).toBeVisible();
    await user.fill("writer");
    await secret.fill(SECRET);
    await button("Save changes").click();
    await expect.element(page.getByText("Saved Billing", { exact: true })).toBeVisible();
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
    // Leaving the empty host shows a message, which must not move the click away.
    await page.getByLabelText("Host").click();
    const heading = page.getByRole("heading", { name: "Account for changes" });
    await expect.element(heading).toBeVisible();
    await page.getByRole("radio", { name: "MySQL" }).click();
    await expect.element(heading).toBeVisible();
    await page.getByRole("radio", { name: "SQLite" }).click();
    await expect.element(heading).not.toBeInTheDocument();
  });

  it("shows field problems beside the field and does not send", async () => {
    const { transport } = await mountSetup();
    await button("Continue").click();
    await expect.element(page.getByText(/Enter the host/i).first()).toBeVisible();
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
    await page.getByRole("button", { name: "Test connection" }).click();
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
    await page.getByRole("button", { name: "Test connection" }).click();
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
    await page.getByRole("button", { name: "Test connection" }).click();
    await expect.element(page.getByRole("alert").getByText(OTHER_FINGERPRINT)).toBeVisible();
    await expect
      .element(page.getByRole("alert").getByText(FINGERPRINT, { exact: true }))
      .toBeVisible();
    const replace = page.getByRole("button", { name: /Replace the pinned key/ });
    await expect.element(replace).toHaveAttribute("aria-disabled", "true");
  });

  it("requires a choice when another database answers", async () => {
    const { transport } = await mountSetup({
      draft: saved(),
      reports: [passedReport({ identity: "different" })],
    });
    await page.getByRole("button", { name: "Test connection" }).click();
    await expect.element(page.getByText(/another database/i).first()).toBeVisible();
    const save = button("Save changes");
    await expect.element(save).toHaveAttribute("aria-disabled", "true");
    await save.click({ force: true });
    expect(transport.requests.some((r) => r.kind === "saveDraft")).toBe(false);
    await page.getByRole("radio", { name: /Use this database/ }).click();
    await expect.element(save).not.toHaveAttribute("aria-disabled", "true");
  });

  it("shows the access script with a copy button when agents are refused", async () => {
    await mountSetup({
      draft: saved(),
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
    await page.getByRole("button", { name: "Test connection" }).click();
    await expect.element(page.getByText("The account can write.")).toBeVisible();
    // Signing in with another login is the shorter way, so the script waits behind its title.
    await page.getByText("Script for a read-only account").click();
    await expect.element(page.getByRole("button", { name: /Copy/ })).toBeVisible();
  });

  it("creates the accounts for a stored connection, and shows the names it uses now", async () => {
    const { transport } = await mountSetup({
      draft: saved(),
      reports: [
        passedReport({
          agentAccess: { kind: "refused", reasons: ["The account can write."] },
          accountCreation: { kind: "possible" },
        }),
      ],
    });
    await button("Test connection").click();
    await expect.element(page.getByRole("checkbox", { name: /Create them/ })).toBeChecked();
    await button("Save changes").click();
    await expect.element(page.getByText("Saved Billing", { exact: true })).toBeVisible();
    await expect.element(page.getByText(/Mirno created/)).toBeVisible();
    await expect
      .element(page.getByLabelText("User name", { exact: true }))
      .toHaveValue("mirno_reader_1a2b3c4d");
    await expect
      .element(page.getByLabelText(/User name for changes/))
      .toHaveValue("mirno_writer_5e6f7a8b");
    const save = transport.requests.find((r) => r.kind === "saveDraft");
    expect(save).toMatchObject({ createAccounts: true });
    // The next save is an ordinary one.
    await page.getByLabelText("Name", { exact: true }).fill("Bills");
    await button("Save changes").click();
    await expect.element(page.getByText("Saved Bills", { exact: true })).toBeVisible();
    const last = transport.requests.filter((r) => r.kind === "saveDraft").at(-1);
    expect(last).toMatchObject({ createAccounts: false });
  });

  it("offers no accounts for a stored connection that is closed to agents", async () => {
    const refused = passedReport({
      agentAccess: { kind: "refused", reasons: ["The account can write."] },
      accountCreation: { kind: "possible" },
    });
    await mountSetup({ draft: { ...saved(), agentReads: "never" }, reports: [refused] });
    await button("Test connection").click();
    await expect.element(page.getByText("The account can write.")).toBeVisible();
    expect(page.getByRole("checkbox", { name: /Create them/ }).elements()).toHaveLength(0);
  });

  it("says that a server on this computer needs no certificate", async () => {
    const untrusted = passedReport({
      outcome: "failed",
      steps: [{ step: "tls", status: "failed", message: "The certificate is not trusted." }],
      server: null,
      tables: null,
    });
    await mountSetup({ draft: saved(), reports: [untrusted, untrusted] });
    await button("Test connection").click();
    await expect.element(page.getByText("The certificate is not trusted.")).toBeVisible();
    expect(button("Connect without encryption").elements()).toHaveLength(0);
    await page.getByLabelText("Host", { exact: true }).fill("localhost");
    await button("Test connection").click();
    await button("Connect without encryption").click();
    await expect
      .element(page.getByRole("radio", { name: /No encryption, for this computer only/ }))
      .toBeChecked();
  });

  it("marks a report out of date after an edit", async () => {
    await mountSetup({ draft: saved() });
    await page.getByRole("button", { name: "Test connection" }).click();
    await expect.element(page.getByText("Connected.")).toBeVisible();
    await userEvent.type(page.getByLabelText("Host"), "x");
    await expect.element(page.getByText(/changed the form after this test/i)).toBeVisible();
  });
});

describe("what the footer says about the check", () => {
  it("says it plainly before a check, after one, and after an edit, also for a saved connection", async () => {
    await mountSetup({ draft: saved() });
    const footer = page.getByRole("contentinfo");
    await expect.element(footer.getByText("These settings have not been tested.")).toBeVisible();
    await page.getByRole("button", { name: "Test connection" }).click();
    await expect
      .element(footer.getByText(/These settings were tested\. Mirno connected/))
      .toBeVisible();
    await userEvent.type(page.getByLabelText("Host"), "x");
    await expect
      .element(footer.getByText(/You changed the settings after the last test/))
      .toBeVisible();
  });

  it("still lets a save go ahead without a check", async () => {
    const { transport } = await mountSetup({ draft: saved() });
    await button("Save changes").click();
    await expect.element(page.getByText("Saved Billing", { exact: true })).toBeVisible();
    expect(transport.requests.some((r) => r.kind === "saveDraft")).toBe(true);
  });

  it("names a connection that could not read its tables instead of claiming it did", async () => {
    await mountSetup({
      draft: saved(),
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
    await page.getByRole("button", { name: "Test connection" }).click();
    await expect.element(page.getByText("Connected, but the tables were not read")).toBeVisible();
  });
});

describe("a new connection", () => {
  it("is made in three steps, and says so", async () => {
    const { transport } = await mountSetup();
    await expect.element(question("Connect to a database")).toBeVisible();
    await expect.element(page.getByText("Step 1 of 3")).toBeVisible();
    await expect.element(page.getByRole("radio", { name: "PostgreSQL" })).toHaveFocus();
    await toPurpose();
    await expect
      .element(page.getByText("Connected. Read 12 tables and views.").first())
      .toBeVisible();
    await expect.element(page.getByText("Step 2 of 3")).toBeVisible();
    await expect.element(page.getByRole("radio", { name: "Local" })).toHaveFocus();
    // Nothing is chosen for the person.
    expect(document.querySelector("input[name='environment']:checked")).toBeNull();
    await page.getByRole("radio", { name: "Local" }).click();
    await expect.element(page.getByLabelText("Name", { exact: true })).toHaveValue("billing");
    await button("Continue").click();

    await expect.element(page.getByText("Step 3 of 3")).toBeVisible();
    await expect.element(page.getByRole("radio", { name: /Ask me/ })).toHaveFocus();
    await page.getByRole("radio", { name: "Read without asking" }).click();
    await expect
      .element(page.getByRole("checkbox", { name: "password_hash in accounts" }))
      .toBeChecked();
    await page.getByRole("checkbox", { name: "recovery_code in accounts" }).click();
    await button("Choose others").click();
    await expect.element(page.getByLabelText("Search columns")).toHaveFocus();
    await page.getByLabelText("Search columns").fill("email");
    await page.getByRole("checkbox", { name: "email in accounts" }).click();
    await button("Done").click();
    await expect.element(page.getByRole("checkbox", { name: "email in accounts" })).toBeChecked();
    await expect.element(page.getByText("Changes always need your approval.")).toBeVisible();
    await button("Add connection").click();
    await expect.element(page.getByText("Added billing")).toBeVisible();

    const save = transport.requests.find((r) => r.kind === "saveDraft");
    expect(save?.kind === "saveDraft" && save.draft).toMatchObject({
      name: "billing",
      environment: "local",
      agentReads: "withoutAsking",
      restrictedColumns: [
        { table: "accounts", column: "password_hash" },
        { table: "accounts", column: "email" },
      ],
    });
  });

  it("asks for the first project with one field, which Continue saves", async () => {
    const { transport } = await mountSetup({ projects: [] }, null);
    await toPurpose();
    await page.getByRole("radio", { name: "Local" }).click();
    expect(page.getByRole("combobox").elements()).toHaveLength(0);
    expect(button(/Create project|New project/).elements()).toHaveLength(0);
    const project = page.getByLabelText("Project");
    await button("Continue").click();
    await expect.element(page.getByText("Enter a name for the project.")).toBeVisible();
    await project.fill("Shop");
    await userEvent.keyboard("{Enter}");
    await expect.element(question("What may agents do here?")).toBeVisible();
    expect(transport.requests.some((r) => r.kind === "createProject" && r.name === "Shop")).toBe(
      true,
    );
  });

  it("says that a test worked, and that it no longer counts after an edit", async () => {
    const { transport } = await mountSetup();
    await fillServer();
    await button("Test connection").click();
    const footer = page.getByRole("contentinfo");
    const result = footer.getByText("Connected. Read 12 tables and views.");
    await expect.element(result).toBeVisible();
    // The step stays, and so does the place of the person in it.
    await expect.element(question("Connect to a database")).toBeVisible();
    await expect.element(button("Test connection")).toHaveFocus();
    await page.getByLabelText("Database").fill("shop");
    await expect.element(result).not.toBeInTheDocument();
    await expect
      .element(page.getByText("You changed the connection after the test."))
      .toBeVisible();
    expect(transport.requests.some((r) => r.kind === "saveDraft")).toBe(false);
  });

  it("shows where a test stopped", async () => {
    await mountSetup({
      reports: [
        passedReport({
          outcome: "failed",
          steps: [{ step: "login", status: "failed", message: "The server refused the login." }],
          server: null,
          identity: "notChecked",
          agentAccess: { kind: "notChecked" },
          tables: null,
        }),
        passedReport(),
      ],
    });
    await fillServer();
    await button("Test connection").click();
    await expect.element(page.getByText("The server refused the login.")).toBeInViewport();
    await button("Test connection").click();
    await expect.element(page.getByText("The server refused the login.")).not.toBeInTheDocument();
    await expect
      .element(page.getByRole("contentinfo").getByText("Connected. Read 12 tables and views."))
      .toBeVisible();
  });

  it("says beside the button when Mirno could not try at all", async () => {
    await mountSetup({ checkError: { code: "INTERNAL", message: "The service is starting." } });
    await fillServer();
    await button("Test connection").click();
    const footer = page.getByRole("contentinfo");
    await expect.element(footer.getByText("The service is starting.")).toBeVisible();
  });

  it("asks how to reach the server before it asks for a second account", async () => {
    await mountSetup();
    await expect.element(button("Test connection")).toBeVisible();
    const parts = page.getByRole("heading", { level: 2 }).elements();
    expect(parts.map((part) => part.textContent?.trim())).toEqual([
      "Server",
      "Password",
      "SSH tunnel",
      "Encryption",
      "Account for changes",
    ]);
  });

  it("asks for a password once", async () => {
    await mountSetup();
    await expect.element(page.getByLabelText("Password (optional)")).toBeVisible();
    expect(page.getByText("No password is saved.").elements()).toHaveLength(0);
    expect(page.getByText("Password", { exact: true }).elements()).toHaveLength(1);
  });

  it("goes on with Enter in a field", async () => {
    await mountSetup();
    await fillServer();
    await userEvent.keyboard("{Enter}");
    await expect.element(question("What is this database?")).toBeVisible();
  });

  it("is added with the keyboard alone: Enter goes on from any answer", async () => {
    const { transport } = await mountSetup();
    await fillServer();
    // The first step opens on the choice of the engine.
    (page.getByRole("radio", { name: "PostgreSQL" }).element() as HTMLElement).focus();
    await userEvent.keyboard("{Enter}");
    await expect.element(question("What is this database?")).toBeVisible();
    await expect.element(page.getByRole("radio", { name: "Local" })).toHaveFocus();
    // Enter does not answer the question for the person.
    await userEvent.keyboard("{Enter}");
    await expect.element(question("What is this database?")).toBeVisible();
    expect(document.querySelector("input[name='environment']:checked")).toBeNull();
    await userEvent.keyboard(" {Enter}");
    await expect.element(question("What may agents do here?")).toBeVisible();
    await expect.element(page.getByRole("radio", { name: /Ask me/ })).toHaveFocus();
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByText("Added billing")).toBeVisible();
    const save = transport.requests.find((r) => r.kind === "saveDraft");
    expect(save?.kind === "saveDraft" && save.draft.agentReads).toBe("ask");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => transport.requests.at(-1)?.kind).toBe("showConnection");
    // This page is no window of its own, so it says how to close it.
    await expect.element(page.getByText(/with its own close button/)).toBeVisible();
  });

  it("goes on in the main window with what was added, or only closes", async () => {
    const close = vi.spyOn(window, "close").mockImplementation(() => undefined);
    const { transport } = await mountSetup();
    await toAgents();
    await button("Add connection").click();
    await expect.element(button("Close")).toBeVisible();
    await button("Close").click();
    expect(close).toHaveBeenCalledTimes(1);
    expect(transport.requests.at(-1)?.kind).toBe("saveDraft");
    await button("Open Billing").click();
    await expect.poll(() => close.mock.calls.length).toBe(2);
    expect(transport.requests.at(-1)).toEqual({ kind: "showConnection", connectionId: "con_new" });
    close.mockRestore();
  });

  it("stays and says why when the main window cannot show it", async () => {
    const close = vi.spyOn(window, "close").mockImplementation(() => undefined);
    await mountSetup({ showError: { code: "NOT_FOUND", message: "It is not there any more." } });
    await toAgents();
    await button("Add connection").click();
    await button("Open Billing").click();
    await expect.element(page.getByText("It is not there any more.")).toBeVisible();
    expect(close).not.toHaveBeenCalled();
    close.mockRestore();
  });

  it("goes on with Enter after a click beside the fields", async () => {
    await mountSetup();
    await fillServer();
    (document.activeElement as HTMLElement).blur();
    await userEvent.keyboard("{Enter}");
    await expect.element(question("What is this database?")).toBeVisible();
  });

  it("does not run through the steps while Enter is held down", async () => {
    const { transport } = await mountSetup();
    await toPurpose();
    await page.getByRole("radio", { name: "Local" }).click();
    await userEvent.keyboard("{Enter>5/}");
    await expect.element(question("What may agents do here?")).toBeVisible();
    expect(transport.requests.some((r) => r.kind === "saveDraft")).toBe(false);
  });

  it("does not add the connection with Enter in the search for columns", async () => {
    const { transport } = await mountSetup();
    await toAgents();
    await button("Choose others").click();
    await page.getByLabelText("Search columns").fill("email");
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("checkbox", { name: "email in accounts" })).toBeVisible();
    expect(transport.requests.some((r) => r.kind === "saveDraft")).toBe(false);
  });

  it("does not go on behind the question about closing", async () => {
    const { transport } = await mountSetup();
    await fillServer();
    await button("Cancel").click();
    await expect.element(page.getByText("Close without saving?")).toBeVisible();
    (document.activeElement as HTMLElement).blur();
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByText("Close without saving?")).toBeVisible();
    expect(transport.requests.some((r) => r.kind === "checkDraft")).toBe(false);
  });

  it("offers reading without a question for a local database only", async () => {
    await mountSetup();
    await toPurpose();
    await page.getByRole("radio", { name: "Test copy" }).click();
    const dump = page.getByRole("checkbox", { name: /holds a copy of production/ });
    await expect.element(dump).toBeChecked();
    await dump.click();
    await expect.element(dump).not.toBeChecked();
    await expect.element(page.getByRole("radio", { name: "Test copy" })).toBeChecked();
    await button("Continue").click();
    await expect.element(page.getByRole("radio", { name: /Ask me/ })).toBeChecked();
    expect(page.getByRole("radio", { name: "Read without asking" }).elements()).toHaveLength(0);
    await expect.element(page.getByText(/is for databases marked Local/)).toBeVisible();
    await page.getByRole("radio", { name: "No access" }).click();
    // There is nothing to hide from agents that read nothing.
    expect(page.getByText("Hide these columns from agents").elements()).toHaveLength(0);
  });

  it("shows why it could not connect, and lets the person go on or try again", async () => {
    await mountSetup({
      reports: [
        passedReport({
          outcome: "failed",
          steps: [{ step: "login", status: "failed", message: "The server refused the login." }],
          server: null,
          identity: "notChecked",
          agentAccess: { kind: "notChecked" },
          tables: null,
        }),
        passedReport(),
      ],
    });
    await fillServer();
    await button("Continue").click();
    await expect.element(page.getByText("The server refused the login.")).toBeVisible();
    await expect.element(question("Connect to a database")).toBeVisible();
    await button("Continue without connecting").click();
    await expect.element(page.getByText(/has not connected yet/)).toBeVisible();
    await page.getByRole("radio", { name: "Production" }).click();
    await button("Continue").click();
    await button("List the columns").click();
    await expect
      .element(page.getByRole("checkbox", { name: "password_hash in accounts" }))
      .toBeChecked();
  });

  /** A login that can write, as most people have for a database of their own. */
  const refused = (over: Partial<CheckReport> = {}) =>
    passedReport({
      agentAccess: { kind: "refused", reasons: ["The account can write."] },
      accessScript: { kind: "script", sql: "CREATE ROLE mirno_reader;", notes: [] },
      accountCreation: { kind: "possible" },
      ...over,
    });
  const make = () => page.getByRole("checkbox", { name: /Create them/ });

  it("creates the accounts with the connection, without a script to run", async () => {
    const { transport } = await mountSetup({ reports: [refused()] });
    await toAgents();
    await expect.element(make()).toBeChecked();
    expect(page.getByText("The account can write.").elements()).toHaveLength(0);
    expect(button(/script/).elements()).toHaveLength(0);
    // Another computer's server, so the system asks as well.
    await expect.element(page.getByText(/Your system asks you to confirm/)).toBeVisible();
    await button("Add connection").click();
    await expect.element(page.getByText("Added Billing").first()).toBeVisible();
    await expect.element(page.getByText(/mirno_reader_\w+/)).toBeVisible();
    await expect.element(page.getByText(/mirno_writer_\w+/)).toBeVisible();
    const save = transport.requests.find((r) => r.kind === "saveDraft");
    expect(save).toMatchObject({ createAccounts: true });
  });

  it("asks nothing more for a server on this computer", async () => {
    await mountSetup({ reports: [refused()] });
    await fillServer();
    await page.getByLabelText("Host").fill("127.0.0.1");
    await button("Continue").click();
    await page.getByRole("radio", { name: "Local" }).click();
    await button("Continue").click();
    await page.getByRole("radio", { name: "Read without asking" }).click();
    await expect.element(make()).toBeChecked();
    expect(page.getByText(/Your system asks you/).elements()).toHaveLength(0);
  });

  it("keeps the typed login and shows the script to someone who wants that", async () => {
    const { transport } = await mountSetup({ reports: [refused()] });
    await toAgents();
    await make().click();
    await expect.element(page.getByText("The account can write.")).toBeVisible();
    await expect.element(button(/Show a script/)).toBeVisible();
    await button("Add connection").click();
    await expect.element(page.getByText("Added Billing").first()).toBeVisible();
    const save = transport.requests.find((r) => r.kind === "saveDraft");
    expect(save).toMatchObject({ createAccounts: false });
  });

  it("creates nothing when agents have no access, or when secrets cannot be kept", async () => {
    const { transport } = await mountSetup({
      reports: [refused()],
      secureStorage: { available: false, reason: "The keychain is locked." },
    });
    await toAgents();
    await expect.element(page.getByText("The account can write.")).toBeVisible();
    expect(make().elements()).toHaveLength(0);
    await page.getByRole("radio", { name: "No access" }).click();
    await button("Add connection").click();
    await expect.element(page.getByText("Added Billing").first()).toBeVisible();
    const save = transport.requests.find((r) => r.kind === "saveDraft");
    expect(save).toMatchObject({ createAccounts: false });
  });

  it("says which login to use when this one cannot create accounts", async () => {
    await mountSetup({
      reports: [refused({ accountCreation: { kind: "impossible", reason: "It cannot." } })],
    });
    await toAgents();
    await expect.element(page.getByText(/such as postgres/)).toBeVisible();
    expect(make().elements()).toHaveLength(0);
    await expect.element(button(/Show a script/)).toBeVisible();
  });

  it("leaves production to a database administrator", async () => {
    await mountSetup({ reports: [refused()] });
    await toPurpose();
    await page.getByRole("radio", { name: "Production", exact: true }).click();
    await page.getByLabelText("Name", { exact: true }).fill("Billing");
    await button("Continue").click();
    await expect.element(page.getByText("The account can write.")).toBeVisible();
    expect(make().elements()).toHaveLength(0);
    await expect.element(button(/Show a script/)).toBeVisible();
  });

  it("says that agents need another account, with a script that fits the choice", async () => {
    await mountSetup({
      reports: [
        passedReport({
          agentAccess: { kind: "refused", reasons: ["The account can write."] },
          accessScript: { kind: "script", sql: "CREATE ROLE mirno_reader;", notes: [] },
        }),
      ],
    });
    await toAgents();
    await expect.element(page.getByText("The account can write.")).toBeVisible();
    await button(/Show a script/).click();
    await expect
      .element(page.getByRole("textbox", { name: "SQL script for a read-only account" }))
      .toHaveValue("CREATE ROLE mirno_reader;");
    await page.getByRole("radio", { name: "No access" }).click();
    expect(page.getByText("The account can write.").elements()).toHaveLength(0);
  });

  it("says it is waiting for the yes that lets agents read", async () => {
    await mountSetup({ confirmMs: 600 });
    await toAgents();
    await page.getByRole("radio", { name: "Read without asking" }).click();
    await button("Add connection").click();
    await expect.element(page.getByText(/confirm in the Mirno dialog that agents/)).toBeVisible();
  });
});

describe("what agents may do on a stored connection", () => {
  it("announces the system's question only when a save brings it", async () => {
    await mountSetup({
      draft: saved({
        agentReads: "withoutAsking",
        restrictedColumns: [{ table: "accounts", column: "email" }],
      }),
    });
    const announced = page.getByText(/Your system asks you to confirm/);
    await expect.element(page.getByText("Programs you paired still ask.")).toBeVisible();
    expect(announced.elements()).toHaveLength(0);
    // Showing a hidden column lets agents read more than was confirmed.
    await page.getByRole("checkbox", { name: "email in accounts" }).click();
    await expect.element(announced).toBeVisible();
  });

  it("is on the page with everything else, with what is hidden now", async () => {
    const { transport } = await mountSetup({
      draft: saved({
        agentReads: "withoutAsking",
        restrictedColumns: [{ table: "accounts", column: "email" }],
      }),
    });
    await expect.element(page.getByRole("radio", { name: "Read without asking" })).toBeChecked();
    await expect.element(page.getByRole("checkbox", { name: "email in accounts" })).toBeChecked();
    await button("List the columns").click();
    const hash = page.getByRole("checkbox", { name: "password_hash in accounts" });
    // It is a suggestion. The person decided this connection before.
    await expect.element(hash).not.toBeChecked();
    await hash.click();
    await page.getByRole("radio", { name: "Production" }).click();
    await expect.element(page.getByRole("radio", { name: /Ask me/ })).toBeChecked();
    await button("Save changes").click();
    await expect.element(page.getByText("Saved Billing", { exact: true })).toBeVisible();
    const save = transport.requests.find((r) => r.kind === "saveDraft");
    expect(save?.kind === "saveDraft" && save.draft).toMatchObject({
      agentReads: "ask",
      restrictedColumns: [
        { table: "accounts", column: "email" },
        { table: "accounts", column: "password_hash" },
      ],
    });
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
    await page.getByLabelText("Host").fill("half.example.test");
    await page.getByRole("button", { name: "Cancel" }).click();
    await expect.element(page.getByRole("alertdialog")).toBeVisible();
    await page.getByRole("button", { name: "Keep editing" }).click();
    await expect.element(page.getByLabelText("Host")).toHaveValue("half.example.test");
  });

  it("closes the window from the question, once, without asking again, and keeps the password until then", async () => {
    const close = vi.spyOn(window, "close").mockImplementation(() => undefined);
    await mountSetup();
    await page.getByLabelText("Host").fill("half.example.test");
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
    await page.getByLabelText("Host").fill("half.example.test");
    const dirty = new Event("beforeunload", { cancelable: true });
    window.dispatchEvent(dirty);
    expect(dirty.defaultPrevented).toBe(true);
  });

  it("says the service is not reachable when loading fails", async () => {
    await mountSetup({ loadError: { code: "DISCONNECTED", message: "Not connected." } });
    await expect.element(page.getByText("Not connected.")).toBeVisible();
  });
});
