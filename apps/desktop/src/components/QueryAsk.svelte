<script lang="ts">
  import { useApp } from "../context";
  import { FIX_IT, aboutStatement, fixableProblem } from "../lib/ask-about";
  import type { QueryTab } from "../lib/state/tabs.svelte";
  import { useQueryHere } from "../lib/use-query";
  import { suggestQuestions } from "../lib/suggest";
  import AgentAnswer from "./AgentAnswer.svelte";
  import AgentAsk from "./AgentAsk.svelte";

  /** Has the agent write the query of a tab that has no result, or correct the one that failed. */
  let { tab }: { tab: QueryTab } = $props();
  const app = useApp();

  const problem = $derived(fixableProblem(tab));
  const written = $derived(tab.sql.trim() !== "");
  const catalog = $derived(app.connections.catalogs.get(tab.connectionId)?.catalog ?? null);
  const ideas = $derived(
    problem || written
      ? []
      : suggestQuestions(app.providers.selected, catalog).map((question) => ({
          label: question,
          question,
        })),
  );
</script>

<div class="query-ask">
  <AgentAnswer
    ask={tab.asks.query}
    label="Query from the agent"
    doing={problem ? "is looking for the cause" : "is writing a query"}
    onUse={(version, from) => void useQueryHere(app, tab, version, from)}
  />
  <AgentAsk
    ask={tab.asks.query}
    title={problem ? "Let the agent fix it" : "What do you want to know?"}
    quiet={problem !== null}
    main={problem ? FIX_IT : null}
    {ideas}
    field={problem
      ? { label: "Say what you wanted", placeholder: "Or say what you wanted" }
      : { label: "Describe what you want to know", placeholder: "Ask in your own words" }}
    goesAlong={problem
      ? "The SQL, its values and the error go along."
      : written
        ? "The SQL in the editor and its values go along."
        : null}
    question={(text) => aboutStatement(app.runner, tab, text)}
  />
</div>

<style>
  .query-ask {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    align-content: start;
    gap: 12px;
    padding: 12px 20px;
    overflow: auto;
  }
</style>
