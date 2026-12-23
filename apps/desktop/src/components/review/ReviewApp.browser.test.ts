import { describe, expect, it } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import type { ProposalState } from "@mirno/contracts";
import { createMemoryReview, type MemoryReviewOptions } from "../../lib/testing/review-memory";
import ReviewApp from "./ReviewApp.svelte";

async function open(options: MemoryReviewOptions = {}) {
  const transport = createMemoryReview(options);
  await render(ReviewApp, { transport, startupError: null, proposalId: "prp_accounts" });
  return transport;
}

const approve = () => page.getByRole("button", { name: "Approve 3 updates once" });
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
        },
        {
          key: [{ column: "id", value: { t: "int", v: "203" } }],
          before: [{ column: "status", value: text("active") }],
          after: [],
        },
        {
          key: [{ column: "id", value: { t: "int", v: "300" } }],
          before: [{ column: "status", value: text("active") }],
          after: [{ column: "status", value: text("active") }],
        },
      ],
    };
    await open({ finds });
    await expect.element(page.getByText(finds.summary)).toBeVisible();
    await expect.element(page.getByRole("columnheader", { name: "Current status" })).toBeVisible();
    await expect.element(page.getByRole("cell", { name: "locked" })).toBeVisible();
    await expect.element(page.getByRole("cell", { name: "Row deleted" })).toBeVisible();
    // The same value twice would leave a person wondering what the conflict is.
    expect(page.getByText("Another column changed").elements()).toHaveLength(1);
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
});
