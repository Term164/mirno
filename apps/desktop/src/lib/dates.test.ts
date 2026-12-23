import { describe, expect, it } from "vitest";
import { dateGroup, groupByDate, relativeTime } from "./dates";

const now = new Date(2026, 11, 22, 15, 0, 0).getTime();
const at = (days: number, hour = 9) => new Date(2026, 11, 22 - days, hour, 0, 0).toISOString();

describe("dateGroup", () => {
  it("groups by calendar day, not by 24 hour windows", () => {
    expect(dateGroup(at(0, 0), now)).toBe("Today");
    expect(dateGroup(at(1, 23), now)).toBe("Yesterday");
    expect(dateGroup(at(3), now)).toBe("Previous 7 days");
    expect(dateGroup(at(30), now)).toBe("Earlier");
  });

  it("treats an unreadable date as earlier", () => {
    expect(dateGroup("not a date", now)).toBe("Earlier");
  });
});

describe("groupByDate", () => {
  it("orders groups and sorts newest first, leaving empty groups out", () => {
    const grouped = groupByDate(
      [
        { id: "old", updatedAt: at(40) },
        { id: "a", updatedAt: at(0, 8) },
        { id: "b", updatedAt: at(0, 12) },
      ],
      now,
    );
    expect(grouped.map((g) => g.group)).toEqual(["Today", "Earlier"]);
    expect(grouped[0]!.items.map((i) => i.id)).toEqual(["b", "a"]);
  });
});

describe("relativeTime", () => {
  it("speaks in plain units", () => {
    expect(relativeTime(new Date(now - 10_000).toISOString(), now)).toBe("just now");
    expect(relativeTime(new Date(now - 5 * 60_000).toISOString(), now)).toBe("5 min ago");
    expect(relativeTime(new Date(now - 3 * 3_600_000).toISOString(), now)).toBe("3 h ago");
    expect(relativeTime(new Date(now - 2 * 86_400_000).toISOString(), now)).toBe("2 d ago");
  });
});
