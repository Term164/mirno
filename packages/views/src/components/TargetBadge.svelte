<script lang="ts">
  import type { Environment, Permission } from "@mirno/contracts";
  import { presentTarget, repeatsEnvironment } from "../format/target";
  import TargetIcon from "./TargetIcon.svelte";

  interface Props {
    environment: Environment;
    permission: Permission;
    snapshotAt?: string | null;
    /** Connection name. Shown on request, and always in the tooltip. */
    name?: string | undefined;
    showName?: boolean;
    /**
     * Says only where, not what the connection allows. For a record of something that happened,
     * such as a receipt: "Read only" next to a saved change would contradict it. The date of a
     * dump stays, because it is part of which data it was.
     */
    whereOnly?: boolean;
    /** "text" is the plain coloured line of the working view. "pill" adds a quiet outline. */
    variant?: "text" | "pill";
    /** For a narrow place: what does not fit on one line goes on the next, the name first. */
    stacked?: boolean;
    /** Says in front of the name what the connection is for, as in "New tabs · Local". */
    before?: string | undefined;
  }

  let {
    environment,
    permission,
    snapshotAt = null,
    name,
    showName = false,
    whereOnly = false,
    variant = "text",
    stacked = false,
    before,
  }: Props = $props();

  const presentation = $derived(presentTarget({ environment, permission, snapshotAt }));
  /** A name that only repeats the environment adds nothing, so it is left out. */
  const showNameNow = $derived(
    showName && name !== undefined && !repeatsEnvironment(environment, name),
  );
  const detailShown = $derived(!whereOnly || presentation.snapshot);
  const text = $derived(detailShown ? presentation.text : presentation.environment);
  const tooltip = $derived(name ? `${name} · ${text}` : text);
</script>

{#snippet purpose()}{#if before}<span class="before">{before} ·&nbsp;</span>{/if}{/snippet}

<span
  class={["badge", variant, { stacked, named: showNameNow }]}
  data-tone={presentation.tone}
  data-environment={environment}
  title={tooltip}
>
  <TargetIcon {environment} />
  {#if showNameNow && name}
    <span class="name">{@render purpose()}<span>{name}</span></span>
    <span class="sep" aria-hidden="true">/</span>
    <span class="mirno-sr-only">, </span>
  {/if}
  <span class="what">
    <span class="env">
      {#if !(showNameNow && name)}{@render purpose()}{/if}<span>{presentation.environment}</span>
    </span>
    {#if detailShown}
      <span class="rest">
        <span class="sep" aria-hidden="true">·</span>
        <span class="mirno-sr-only">, </span>
        <span class="perm">{presentation.detail}</span>
      </span>
    {/if}
  </span>
</span>

<style>
  .badge {
    /* Keeps the hidden commas inside the badge. Placed against the page they made it scroll. */
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    max-width: 100%;
    font-family: var(--mirno-font-sans);
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
    font-weight: 600;
    white-space: nowrap;
    min-height: var(--mirno-hit);
    --tone: var(--mirno-accent);
    color: var(--tone);
  }
  .badge[data-tone="info"] {
    --tone: var(--mirno-info);
  }
  .badge[data-tone="review"] {
    --tone: var(--mirno-review);
  }
  .badge[data-tone="production"] {
    --tone: var(--mirno-production);
  }
  .pill {
    padding: 0 10px;
    border: 1px solid color-mix(in srgb, var(--tone) 55%, transparent);
    border-radius: var(--mirno-radius-control);
    background: color-mix(in srgb, var(--tone) 8%, var(--mirno-surface));
  }
  .before {
    flex: none;
    color: var(--mirno-muted);
    font-weight: 500;
  }
  .what,
  .rest {
    display: contents;
  }
  .stacked {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    row-gap: 0;
    padding-block: 4px;
  }
  .stacked > .sep {
    display: none;
  }
  /* The dot stands in the space before a part, and that space is cut off at the start of a line. */
  .stacked .what {
    --dot: 11px;
    display: flex;
    flex-wrap: wrap;
    grid-column: 2;
    margin-left: calc(-1 * var(--dot));
    clip-path: inset(0 0 0 var(--dot));
  }
  .stacked.named .what {
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  .stacked .env {
    flex: 0 1 auto;
    padding-left: var(--dot);
    white-space: normal;
  }
  .stacked .what .sep {
    width: var(--dot);
    text-align: center;
  }
  .stacked .rest {
    display: flex;
  }
  /* Only the name gives way. The environment and what is allowed always show in full. */
  .env,
  .perm,
  .sep {
    flex: none;
  }
  .name {
    min-width: 4ch;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--mirno-ink);
    font-weight: 500;
  }
  .sep {
    opacity: 0.75;
  }
</style>
