import { counted } from "@mirno/views/plain";

/** One span along the tab strip, in pixels from the same origin. */
export interface Span {
  readonly start: number;
  readonly end: number;
}

/** Whether all of `mark` is shown inside `frame`. A pixel of rounding does not count as hidden. */
export function shownWithin(mark: Span, frame: Span): boolean {
  return mark.start >= frame.start - 1 && mark.end <= frame.end + 1;
}

/** How many marks the person cannot see without scrolling the strip. */
export function countOutOfView(marks: readonly Span[], frame: Span): number {
  return marks.filter((mark) => !shownWithin(mark, frame)).length;
}

/** What the button for the list of tabs says to someone who cannot see it. */
export function tabListLabel(open: number, newOutOfView: number): string {
  const all = counted(open, "open tab", "open tabs");
  if (newOutOfView === 0) return `${all}. Show the list`;
  const hidden = counted(
    newOutOfView,
    "tab out of view has a new result",
    "tabs out of view have a new result",
  );
  return `${all}. ${hidden}. Show the list`;
}
