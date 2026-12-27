import type { ToolActivity } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { progressOf } from "./progress";
import type { UiMessage, UiPart } from "./state/conversation.svelte";

const began = Date.parse("2026-12-26T09:00:00Z");

const answer = (parts: UiPart[], streaming = true): UiMessage => ({
  id: "msg_1",
  role: "agent",
  author: "Claude Code",
  target: null,
  parts,
  createdAt: new Date(began).toISOString(),
  streaming,
  outcome: null,
  error: null,
  turnId: "turn_1",
});

const tool = (callId: string, state: ToolActivity["state"], summary: string): UiPart => ({
  kind: "tool",
  activity: { callId, tool: "run_read_query", summary, detail: null, state },
});

describe("what an answer in the making says", () => {
  it("names the step and how long the answer has taken", () => {
    const parts = [tool("a", "succeeded", "Read 1 view"), tool("b", "running", "Running a query")];
    expect(progressOf(answer(parts), false, began + 4_300)).toEqual({
      step: "Running a query",
      tool: true,
      elapsed: "4 s",
    });
  });

  it("says that it works between two steps", () => {
    const parts = [tool("a", "succeeded", "Read 1 view")];
    expect(progressOf(answer(parts), false, began + 65_000)).toEqual({
      step: "Working",
      tool: false,
      elapsed: "1 min 5 s",
    });
  });

  it("counts no time in the first second, or on a clock that is behind", () => {
    expect(progressOf(answer([]), false, began + 900)?.elapsed).toBeNull();
    expect(progressOf(answer([]), false, began - 900)?.elapsed).toBeNull();
  });

  it("does not count the time it waits for the person", () => {
    const parts = [tool("a", "running", "Running a query")];
    expect(progressOf(answer(parts), true, began + 9_000)).toEqual({
      step: "Waiting for your decision",
      tool: false,
      elapsed: null,
    });
  });

  it("is silent once the answer is there", () => {
    expect(progressOf(answer([], false), false, began + 9_000)).toBeNull();
  });
});
