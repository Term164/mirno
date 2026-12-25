<script lang="ts">
  import { ChevronRight, CircleAlert, CircleCheck, CircleX, LoaderCircle } from "@lucide/svelte";
  import type { ToolActivity } from "@mirno/contracts";
  import { counted } from "@mirno/views";

  let { activities }: { activities: ToolActivity[] } = $props();
  let open = $state(false);

  const running = $derived(activities.filter((a) => a.state === "running").length);
  const problems = $derived(
    activities.filter((a) => a.state === "failed" || a.state === "denied").length,
  );
  /** Two equal steps are said once. The list below has each of them. */
  const summary = $derived([...new Set(activities.map((a) => a.summary))].join(" · "));
</script>

<div class="activity">
  <button type="button" class="toggle" aria-expanded={open} onclick={() => (open = !open)}>
    <ChevronRight size={14} class={open ? "open" : ""} aria-hidden="true" />
    <span class="sum">{summary}</span>
    {#if running > 0}<LoaderCircle size={14} class="spin" aria-label="Working" />{/if}
    {#if problems > 0}<span class="problem">
        {counted(problems, "problem", "problems")}
      </span>{/if}
  </button>
  {#if open}
    <ul>
      {#each activities as item (item.callId)}
        <li>
          {#if item.state === "succeeded"}<CircleCheck
              size={14}
              aria-label="Succeeded"
            />{:else if item.state === "running"}<LoaderCircle
              size={14}
              aria-label="Running"
            />{:else if item.state === "denied"}<CircleAlert
              size={14}
              aria-label="Denied"
            />{:else}<CircleX
              size={14}
              aria-label={item.state === "cancelled" ? "Cancelled" : "Failed"}
            />{/if}
          <span class="mono">{item.tool}</span>
          <span>{item.summary}</span>
          {#if item.detail}<span class="detail">{item.detail}</span>{/if}
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .toggle {
    display: flex;
    align-items: center;
    gap: 6px;
    max-width: 100%;
    min-height: var(--mirno-hit);
    padding: 0;
    border: 0;
    background: none;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    text-align: left;
  }
  .toggle:hover {
    color: var(--mirno-ink);
  }
  .toggle :global(.open) {
    transform: rotate(90deg);
  }
  .sum {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .problem {
    color: var(--mirno-review);
    font-weight: 700;
  }
  ul {
    margin: 4px 0 0 4px;
    padding: 0 0 0 8px;
    list-style: none;
    border-left: 1px solid var(--mirno-rule);
    display: grid;
    gap: 2px;
    font-size: var(--mirno-text-meta);
    color: var(--mirno-muted);
  }
  li {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
  }
  .mono {
    font-family: var(--mirno-font-mono);
  }
  .detail {
    flex-basis: 100%;
    padding-left: 20px;
    font-family: var(--mirno-font-mono);
    overflow-wrap: anywhere;
  }
  @media (prefers-reduced-motion: no-preference) {
    .toggle :global(.spin) {
      animation: spin 1s linear infinite;
    }
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
