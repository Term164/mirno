import { afterEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import type { ProposalState } from "@mirno/contracts";
import {
  createMemoryReview,
  sampleTest,
  type MemoryReviewOptions,
} from "../../lib/testing/review-memory";
import { lumenConnections } from "../../lib/testing/lumen";
import ReviewApp from "./ReviewApp.svelte";

async function open(options: MemoryReviewOptions = {}) {
  const transport = createMemoryReview(options);
  const shown: string[] = [];
  const show = (id: string) => void shown.push(id);
  await render(ReviewApp, { transport, startupError: null, proposalId: "prp_accounts", show });
  return { ...transport, shown };
}

const approve = () => page.getByRole("button", { name: "Approve 3 updates once" });
/** Counts how often the window was asked to close, and keeps it open. */
const closing = () => vi.spyOn(window, "close").mockImplementation(() => undefined);

afterEach(() => vi.restoreAllMocks());

const kinds = (review: { requests: { kind: string }[] }) => review.requests.map((r) => r.kind);

describe("ReviewApp", () => {
  it("looks the rows of a draft up and shows target, rows, recovery and time, with Cancel in focus", async () => {
    const review = await open();
    await expect.element(approve()).toBeEnabled();
    expect(kinds(review)).toEqual(["loadReview", "preview"]);
    for (const text of ["104", "118", "203"]) {
      await expect.element(page.getByRole("cell", { name: text, exact: true })).toBeVisible();
    }
    await expect.element(page.getByText("No changes have been made.")).toBeVisible();
    await expect.element(page.getByText(/Revert is available for seven days/)).toBeVisible();
    await expect.element(page.getByRole("timer")).toBeVisible();
    await expect.element(page.getByRole("button", { name: "Cancel" })).toHaveFocus();
  });

  it("shows before the approval that the server is reached unencrypted", async () => {
    const connection = {
      ...lumenConnections()[0]!,
      endpoint: "Unencrypted: db.example.test:5432",
    };
    await open({ subject: { connection } });
    await expect.element(approve()).toBeEnabled();
    await expect.element(page.getByText(connection.endpoint, { exact: true })).toBeVisible();
  });

  it("does not approve with the keys that run a query", async () => {
    const review = await open();
    await expect.element(approve()).toBeEnabled();
    await userEvent.keyboard("{Control>}{Enter}{/Control}{Meta>}{Enter}{/Meta}");
    expect(kinds(review)).not.toContain("askApproval");
  });

  it("asks for exactly the preview it shows, once, and then shows the receipt", async () => {
    let answer = () => {};
    const review = await open({ dialog: () => new Promise((done) => (answer = done)) });
    await approve().click();
    await expect.element(page.getByText(/answer in the system dialog/)).toBeVisible();
    await expect.element(approve()).toBeDisabled();
    answer();
    await expect.element(page.getByText("Saved", { exact: true })).toBeVisible();
    expect(review.requests.filter((r) => r.kind === "askApproval")).toEqual([
      { kind: "askApproval", proposalId: "prp_accounts", previewId: "prv_1" },
    ]);
    expect(approve().elements()).toHaveLength(0);
  });

  it("closes after a change was saved, and stays when it was not or when it was a test", async () => {
    const closed = closing();
    const no = await open({ answer: "cancel" });
    await approve().click();
    await expect.element(page.getByText(/You did not approve/)).toBeVisible();
    expect(closed).not.toHaveBeenCalled();
    no.close?.();
    document.body.replaceChildren();

    await open();
    await approve().click();
    await expect.element(page.getByText("Saved", { exact: true })).toBeVisible();
    await expect.poll(() => closed.mock.calls.length).toBe(1);
  });

  it("says that nothing changed after a no, and can ask again", async () => {
    await open({ answer: "cancel" });
    await approve().click();
    await expect.element(page.getByText(/You did not approve/)).toBeVisible();
    await expect.element(approve()).toBeEnabled();
  });

  it("shows why an approval was refused and offers current values", async () => {
    const message = "This preview expired. Fetch current values before approving.";
    const review = await open({
      refuses: { error: { code: "PREVIEW_EXPIRED", message }, state: { kind: "expired" } },
    });
    await approve().click();
    await expect.element(page.getByText(message)).toBeVisible();
    expect(approve().elements()).toHaveLength(0);
    await page.getByRole("button", { name: "Refresh preview" }).click();
    await expect.element(approve()).toBeEnabled();
    expect(kinds(review).filter((k) => k === "askApproval")).toHaveLength(1);
  });

  it("shows a conflict with the values at review and now, and no approval", async () => {
    const text = (v: string) => ({ t: "text" as const, v, truncated: false, bytes: v.length });
    const finds: ProposalState = {
      kind: "conflict",
      summary: "3 rows of accounts changed since the review. No rows were updated.",
      rows: [
        {
          key: [{ column: "id", value: { t: "int", v: "118" } }],
          before: [{ column: "status", value: text("active") }],
          after: [{ column: "status", value: text("locked") }],
          alsoChanged: ["seats"],
        },
        {
          key: [{ column: "id", value: { t: "int", v: "203" } }],
          before: [{ column: "status", value: text("active") }],
          after: [],
          alsoChanged: [],
        },
        {
          key: [{ column: "id", value: { t: "int", v: "300" } }],
          before: [{ column: "status", value: text("active") }],
          after: [{ column: "status", value: text("active") }],
          alsoChanged: ["note", "code"],
        },
      ],
    };
    await open({ finds });
    await expect.element(page.getByText(finds.summary)).toBeVisible();
    await expect.element(page.getByRole("columnheader", { name: "Current status" })).toBeVisible();
    await expect.element(page.getByRole("cell", { name: /^locked/ })).toBeVisible();
    await expect.element(page.getByRole("cell", { name: "Row deleted" })).toBeVisible();
    // The same value twice would leave a person wondering what the conflict is.
    await expect.element(page.getByText("Also changed: note, code")).toBeVisible();
    await expect.element(page.getByText("Also changed: seats")).toBeVisible();
    expect(approve().elements()).toHaveLength(0);
  });

  it("gives the reason a change cannot be applied", async () => {
    await open({ finds: { kind: "ineligible", reason: "The table has no primary key." } });
    await expect.element(page.getByText("The table has no primary key.")).toBeVisible();
    expect(approve().elements()).toHaveLength(0);
  });

  it("does not look anything up again when it only shows what happened", async () => {
    const review = await open({ state: { kind: "expired" } });
    await expect.element(page.getByText("This preview expired")).toBeVisible();
    expect(kinds(review)).toEqual(["loadReview"]);
  });

  it("offers a test on the dump between Cancel and the approval, and goes to it", async () => {
    const review = await open();
    await expect.element(approve()).toBeEnabled();
    const names = page
      .getByRole("button")
      .elements()
      .map((button) => button.textContent?.trim());
    expect(names.slice(-3)).toEqual([
      "Cancel",
      "Test on Production dump",
      "Approve 3 updates once",
    ]);
    await page.getByRole("button", { name: "Test on Production dump" }).click();
    await expect.poll(() => review.shown).toEqual(["prp_test"]);
    expect(review.requests.at(-1)).toEqual({
      kind: "testOnDump",
      proposalId: "prp_accounts",
      connectionId: "con_lumen_dump",
    });
    expect(kinds(review)).not.toContain("askApproval");
  });

  it("cannot be approved while a test is drafted, and can again when that failed", async () => {
    let answer: () => void = () => undefined;
    const waiting = new Promise<void>((resolve) => (answer = resolve));
    const error = { code: "INTERNAL", message: "The test could not be drafted." } as const;
    const review = await open({ testing: () => waiting.then(() => error) });
    const test = page.getByRole("button", { name: "Test on Production dump" });
    await test.click();
    await expect.element(approve()).toBeDisabled();
    await expect.element(test).toBeDisabled();
    expect(page.getByText(/Waiting for your answer/).elements()).toHaveLength(0);
    answer();
    await expect.element(page.getByText(error.message)).toBeVisible();
    await expect.element(approve()).toBeEnabled();
    expect(review.shown).toEqual([]);
  });

  it("offers no test where there is no dump for the change", async () => {
    await open({ subject: { dumps: [] } });
    await expect.element(approve()).toBeEnabled();
    expect(page.getByRole("button", { name: /^Test on/ }).elements()).toHaveLength(0);
  });

  it("shows a test as evidence that approves nothing", async () => {
    const review = await open({ subject: { tests: [sampleTest()] } });
    const evidence = page.getByRole("region", {
      name: "Tested on Production dump · 18 Dec snapshot",
    });
    await expect.element(evidence).toBeVisible();
    await expect.element(evidence.getByText(/same 3 rows.*does not approve/)).toBeVisible();
    await expect.element(page.getByText("No changes have been made.")).toBeVisible();
    await expect.element(page.getByRole("button", { name: "Cancel" })).toHaveFocus();
    await evidence.getByRole("button", { name: "Open the test" }).click();
    expect(review.shown).toEqual(["prp_test"]);
  });

  it("can still test a change that cannot be applied to production", async () => {
    const review = await open({ finds: { kind: "ineligible", reason: "It only reads." } });
    await page.getByRole("button", { name: "Test on Production dump" }).click();
    await expect.poll(() => review.shown).toEqual(["prp_test"]);
  });

  it("says that a test is one, and leads back to the change", async () => {
    const { proposal } = sampleTest();
    const review = await open({ subject: { proposal, dumps: [], meantFor: "Production" } });
    await expect.element(page.getByText("This is a test for Production")).toBeVisible();
    await page.getByRole("button", { name: "Back to Production" }).click();
    expect(review.shown).toEqual(["prp_accounts"]);
  });
});
