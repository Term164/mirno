<script lang="ts">
  import type { ExplainNode } from "@mirno/contracts";
  import { StateNotice, formatCount, inert } from "@mirno/views";
  import { useApp } from "../context";
  import { EXPLAIN_IT, MAKE_IT_FASTER, aboutStatement } from "../lib/ask-about";
  import { canBeAsked } from "../lib/rules/provider";
  import type { QueryTab } from "../lib/state/tabs.svelte";
  import { useQueryHere } from "../lib/use-query";
  import AgentAnswer from "./AgentAnswer.svelte";
  import AgentAsk from "./AgentAsk.svelte";

  interface Props {
    tab: QueryTab;
  }

  let { tab }: Props = $props();
  const app = useApp();
  const agent = $derived(canBeAsked(app.providers.selected));
  const connection = $derived(app.connection(tab.connectionId));
  const supported = $derived(connection?.capabilities.explain.kind === "available");
  const reason = $derived(
    connection?.capabilities.explain.kind === "disabled"
      ? connection.capabilities.explain.reason
      : null,
  );
</script>

{#snippet branch(nodes: ExplainNode[])}
  <ul>
    {#each nodes as node, index (index)}
      <li>
        <span class="label">{inert(node.label)}</span>
        {#if node.detail}<span class="detail">{inert(node.detail)}</span>{/if}
        {#if node.estimatedRows !== null}<span class="est">
            ~{formatCount(node.estimatedRows)} rows (estimate)
          </span>{/if}
        {#if node.estimatedCost}<span class="est">cost {node.estimatedCost} (estimate)</span>{/if}
        {#if node.children.length > 0}{@render branch(node.children)}{/if}
      </li>
    {/each}
  </ul>
{/snippet}

{#snippet plan()}
  {#if tab.explain.status === "idle"}
    <p class="lede">
      Explain shows how the database plans to run the statement under the cursor. It does not run
      the query.
    </p>
    <button type="button" class="m-btn" onclick={() => void app.runner.explain(tab)}>
      Explain this statement
    </button>
  {:else if tab.explain.status === "loading"}
    <p role="status">Asking {connection?.name} for a plan.</p>
  {:else if tab.explain.status === "error"}
    <StateNotice
      tone="production"
      title="No plan"
      body={tab.explain.error.message}
      live="alert"
      actions={[{ label: "Try again", onclick: () => void app.runner.explain(tab) }]}
    />
  {:else}
    {const shown = $derived(tab.explain.plan)}
    <h3>Plan for the statement</h3>
    {@render branch(shown.nodes)}
    {#each shown.caveats as caveat (caveat)}<p class="caveat">{caveat}</p>{/each}
    <details>
      <summary>Raw plan</summary>
      <pre>{shown.raw}</pre>
    </details>
    <button type="button" class="m-btn" onclick={() => void app.runner.explain(tab)}>
      Explain again
    </button>
  {/if}
{/snippet}

<div class="explain">
  {#if !supported}
    <StateNotice
      tone="neutral"
      title="Explain is not available here"
      body={reason ?? "This connection cannot explain statements."}
    />
  {:else if tab.sql.trim() === ""}
    <p class="lede">Write a statement first. Then you can see how the database would run it.</p>
  {:else if agent}
    <AgentAnswer
      ask={tab.asks.plan}
      label="Explanation from the agent"
      doing="is looking at the plan"
      onUse={(version, from) => void useQueryHere(app, tab, version, from)}
    />
    <AgentAsk
      ask={tab.asks.plan}
      title="What do you want to know about this statement?"
      main={EXPLAIN_IT}
      ideas={[MAKE_IT_FASTER]}
      field={{ label: "Ask about this statement", placeholder: "Or ask in your own words" }}
      goesAlong="The SQL and its values go along."
      question={(text) => aboutStatement(app.runner, tab, text)}
    />
    {#if tab.explain.status === "idle"}
      <button type="button" class="m-btn" onclick={() => void app.runner.explain(tab)}>
        Show me the plan
      </button>
    {:else}
      {@render plan()}
    {/if}
  {:else}
    {@render plan()}
  {/if}
</div>

<style>
  .explain {
    padding: 8px 20px 16px;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 8px;
    align-content: start;
  }
  .lede,
  .caveat {
    color: var(--mirno-muted);
  }
  /* A button is as wide as its words. It does not span the pane. */
  .explain :global(.m-btn) {
    justify-self: start;
  }
  h3 {
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
  }
  ul {
    margin: 0;
    padding-left: 16px;
    list-style: "– ";
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-code);
  }
  .detail,
  .est {
    margin-left: 8px;
    color: var(--mirno-muted);
  }
  pre {
    margin: 4px 0 0;
    padding: 8px;
    background: var(--mirno-canvas);
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  summary {
    cursor: pointer;
    min-height: var(--mirno-hit);
    color: var(--mirno-accent);
    font-weight: 600;
  }
</style>
