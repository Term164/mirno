import type { MirnoClient, Proposal, Request } from "@mirno/contracts";
import { describe, expect, it, vi } from "vitest";
import { CellEditing } from "./cell-editing.svelte";

const result = { resultId: "res_1", columns: [{ id: "c_id" }, { id: "c_name" }] } as never;

function client(answer: (request: Request) => unknown) {
  const request = vi.fn(async (r: Request) => answer(r));
  return Object.assign({ request } as unknown as MirnoClient, { calls: request });
}

const edit = (cells: CellEditing, row: number) => cells.edits.set(row, 1, "New", { t: "null" });

describe("CellEditing", () => {
  it("asks once whether the cells can be edited, and again after a failure", async () => {
    const cells = new CellEditing(result);
    const answers = [new Error("lost"), { editing: { kind: "editable" } }];
    const service = client(() => {
      const next = answers.shift();
      if (next instanceof Error) throw next;
      return next;
    });
    await cells.check(service);
    expect(cells.rules?.kind).toBe("readOnly");
    await cells.check(service);
    expect(cells.rules?.kind).toBe("editable");
    await cells.check(service);
    expect(service.calls).toHaveBeenCalledTimes(2);
  });

  it("does not ask for a result that has no id", async () => {
    const cells = new CellEditing({ resultId: null, columns: [] });
    const service = client(() => ({}));
    await cells.check(service);
    expect(service.calls).not.toHaveBeenCalled();
    expect(cells.rules).toBeNull();
  });

  it("sends the edits with the column ids, and lets go of what was sent", async () => {
    const cells = new CellEditing(result);
    const proposal = { id: "prp_1" } as Proposal;
    const service = client(() => ({ proposal }));
    edit(cells, 0);
    expect(await cells.propose(service)).toBe(proposal);
    expect(service.calls).toHaveBeenCalledWith({
      kind: "draftEdits",
      resultId: "res_1",
      edits: [{ row: 0, columnId: "c_name", value: "New" }],
    });
    expect(cells.edits.count).toBe(0);
    expect(cells.proposing).toBe(false);
  });

  it("keeps the edits and the reason when the service refuses, and discard clears both", async () => {
    const cells = new CellEditing(result);
    const service = client(() => {
      throw new Error("Nope.");
    });
    edit(cells, 0);
    expect(await cells.propose(service)).toBeNull();
    expect(cells.error?.message).toBeTruthy();
    expect(cells.edits.count).toBe(1);
    cells.discard();
    expect([cells.edits.count, cells.error]).toEqual([0, null]);
  });

  it("proposes nothing without edits, and not twice at once", async () => {
    const cells = new CellEditing(result);
    const service = client(() => ({ proposal: { id: "prp_1" } }));
    expect(await cells.propose(service)).toBeNull();
    edit(cells, 0);
    const first = cells.propose(service);
    expect(await cells.propose(service)).toBeNull();
    expect(await first).not.toBeNull();
    expect(service.calls).toHaveBeenCalledTimes(1);
  });
});
