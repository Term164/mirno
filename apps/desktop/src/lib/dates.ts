export type DateGroup = "Today" | "Yesterday" | "Previous 7 days" | "Earlier";

const DAY = 86_400_000;

function startOfDay(time: number): number {
  const date = new Date(time);
  return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
}

export function dateGroup(iso: string, now: number): DateGroup {
  const time = Date.parse(iso);
  if (Number.isNaN(time)) return "Earlier";
  const today = startOfDay(now);
  if (time >= today) return "Today";
  if (time >= today - DAY) return "Yesterday";
  if (time >= today - 7 * DAY) return "Previous 7 days";
  return "Earlier";
}

export interface Grouped<T> {
  group: DateGroup;
  items: T[];
}

const ORDER: DateGroup[] = ["Today", "Yesterday", "Previous 7 days", "Earlier"];

/** Newest first within each group. Empty groups are left out. */
export function groupByDate<T extends { updatedAt: string }>(
  items: readonly T[],
  now: number,
): Grouped<T>[] {
  const buckets = new Map<DateGroup, T[]>();
  for (const item of [...items].sort((a, b) => Date.parse(b.updatedAt) - Date.parse(a.updatedAt))) {
    const key = dateGroup(item.updatedAt, now);
    const list = buckets.get(key) ?? [];
    list.push(item);
    buckets.set(key, list);
  }
  return ORDER.flatMap((group) => {
    const list = buckets.get(group);
    return list ? [{ group, items: list }] : [];
  });
}

/** "2 min ago", "3 h ago", "5 d ago". */
export function relativeTime(iso: string, now: number): string {
  const time = Date.parse(iso);
  if (Number.isNaN(time)) return iso;
  const seconds = Math.max(0, Math.round((now - time) / 1000));
  if (seconds < 45) return "just now";
  if (seconds < 3600) return `${Math.max(1, Math.round(seconds / 60))} min ago`;
  if (seconds < 86_400) return `${Math.round(seconds / 3600)} h ago`;
  return `${Math.round(seconds / 86_400)} d ago`;
}
