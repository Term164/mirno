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
  }

  let {
    environment,
    permission,
    snapshotAt = null,
    name,
    showName = false,
    whereOnly = false,
    variant = "text",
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

<span
  class="badge {variant}"
  data-tone={presentation.tone}
  data-environment={environment}
  title={tooltip}
>
  <TargetIcon {environment} />
  {#if showNameNow && name}
    <span class="name">{name}</span>
    <span class="sep" aria-hidden="true">/</span>
    <span class="mirno-sr-only">, </span>
  {/if}
  <span class="env">{presentation.environment}</span>
  {#if detailShown}
    <span class="sep" aria-hidden="true">·</span>
    <span class="mirno-sr-only">, </span>
    <span class="perm">{presentation.detail}</span>
  {/if}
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
