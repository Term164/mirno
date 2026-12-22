<script lang="ts">
  import type { ExplainNode } from "@mirno/contracts";
  import { StateNotice } from "@mirno/views";
  import { useApp } from "../context";
  import type { QueryTab } from "../lib/state/tabs.svelte";
  import { formatCount } from "@mirno/views";

  interface Props {
    tab: QueryTab;
  }

  let { tab }: Props = $props();
  const app = useApp();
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
        <span class="label">{node.label}</span>
        {#if node.detail}<span class="detail">{node.detail}</span>{/if}
        {#if node.estimatedRows !== null}<span class="est">
            ~{formatCount(node.estimatedRows)} rows (estimate)
          </span>{/if}
        {#if node.estimatedCost}<span class="est">cost {node.estimatedCost} (estimate)</span>{/if}
        {#if node.children.length > 0}{@render branch(node.children)}{/if}
      </li>
    {/each}
  </ul>
{/snippet}

<div class="explain">
  {#if !supported}
    <StateNotice
      tone="neutral"
      title="Explain is not available here"
      body={reason ?? "This connection cannot explain statements."}
    />
  {:else if tab.explain.status === "idle"}
    <p class="lede">
      Explain shows how the database plans to run the statement under the cursor. It does not run
      the query.
    </p>
    <button type="button" class="go" onclick={() => void app.runner.explain(tab)}>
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
    {const plan = $derived(tab.explain.plan)}
    <h3>Plan for the statement</h3>
    {@render branch(plan.nodes)}
    {#each plan.caveats as caveat (caveat)}<p class="caveat">{caveat}</p>{/each}
    <details>
      <summary>Raw plan</summary>
      <pre>{plan.raw}</pre>
    </details>
    <button type="button" class="again" onclick={() => void app.runner.explain(tab)}>
      Explain again
    </button>
  {/if}
</div>

<style>
  .explain {
    padding: 8px 20px 16px;
    display: grid;
    gap: 8px;
    align-content: start;
  }
  .lede,
  .caveat {
    color: var(--mirno-muted);
  }
  .caveat {
    font-weight: 600;
    color: var(--mirno-review);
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
    min-height: 24px;
    color: var(--mirno-accent);
    font-weight: 600;
  }
  .go,
  .again {
    justify-self: start;
    min-height: 28px;
    padding: 0 12px;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    font-weight: 600;
  }
</style>
