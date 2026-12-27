import type { Component } from "svelte";
import type { Tab, TabKind } from "../lib/state/tabs.svelte";
import MapView from "./MapView.svelte";
import ProposalView from "./ProposalView.svelte";
import QueryWorkspace from "./QueryWorkspace.svelte";
import RowView from "./RowView.svelte";
import SchemaView from "./SchemaView.svelte";

type TabOf<K extends TabKind> = Extract<Tab, { kind: K }>;

/** The view of each kind of tab. A kind without a view fails the type check. */
const TAB_VIEWS: { [K in TabKind]: Component<{ tab: TabOf<K> }> } = {
  query: QueryWorkspace,
  schema: SchemaView,
  map: MapView,
  row: RowView,
  proposal: ProposalView,
};

/** The view that shows this tab. The record above is what ties each kind to its component. */
export function viewOf<T extends Tab>(tab: T): Component<{ tab: T }> {
  return TAB_VIEWS[tab.kind] as unknown as Component<{ tab: T }>;
}
