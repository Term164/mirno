import type { Component } from "svelte";
import type { RailView } from "../lib/state/ui.svelte";
import ChangeList from "./ChangeList.svelte";
import Explorer from "./Explorer.svelte";
import SavedList from "./SavedList.svelte";
import ThreadList from "./ThreadList.svelte";

/** The lists of the rail in their order. One without a view fails the type check. */
export const RAIL_VIEWS: Record<RailView, { label: string; view: Component }> = {
  threads: { label: "Threads", view: ThreadList },
  explorer: { label: "Explorer", view: Explorer },
  saved: { label: "Saved", view: SavedList },
  changes: { label: "Changes", view: ChangeList },
};
