<script lang="ts">
  import type { Cell, ResultColumn } from "@mirno/contracts";
  import { useApp } from "../context";
  import { aboutResult } from "../lib/ask-about";
  import type { QueryTab } from "../lib/state/tabs.svelte";
  import { PICK_A_CHART, chartIdeas } from "../lib/suggest";
  import AgentAsk from "./AgentAsk.svelte";

  /** Asks the agent for a chart of a tab. */
  interface Props {
    tab: QueryTab;
    /** With the types that the loaded values show. */
    columns: readonly ResultColumn[];
    rows: readonly (readonly Cell[])[];
  }

  let { tab, columns, rows }: Props = $props();
  const app = useApp();

  const catalog = $derived(app.connections.catalogs.get(tab.connectionId)?.catalog ?? null);
  $effect(() => {
    if (!app.connections.catalogs.has(tab.connectionId) && app.connection(tab.connectionId))
      void app.connections.loadCatalog(tab.connectionId);
  });
  const shown = $derived(tab.active?.chart != null || tab.asks.chart.asked !== null);
</script>

<AgentAsk
  ask={tab.asks.chart}
  title={shown ? "Want to see something else?" : "What do you want to see?"}
  main={PICK_A_CHART}
  ideas={chartIdeas(columns, rows, catalog)}
  field={{ label: "Describe a chart", placeholder: "Or describe a chart" }}
  goesAlong="This tab goes along, with the name of its table."
  question={(text, own) =>
    // The words of a person need not say that they want a chart, and the answer belongs here.
    aboutResult(tab, own ? `${text}\n\nShow it as a chart of the attached tab.` : text)}
/>
