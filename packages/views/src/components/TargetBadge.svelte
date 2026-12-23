<script lang="ts">
  import { Archive, FlaskConical, Laptop, Lock, ShieldQuestionMark } from "@lucide/svelte";
  import type { Environment, Permission } from "@mirno/contracts";
  import { environmentLabel, presentTarget } from "../format/target";

  interface Props {
    environment: Environment;
    permission: Permission;
    snapshotAt?: string | null;
    /** Connection name. Shown on request, and always in the tooltip. */
    name?: string | undefined;
    showName?: boolean;
    /** "text" is the plain coloured line of the working view. "pill" adds a quiet outline. */
    variant?: "text" | "pill";
  }

  let {
    environment,
    permission,
    snapshotAt = null,
    name,
    showName = false,
    variant = "text",
  }: Props = $props();

  const presentation = $derived(presentTarget({ environment, permission, snapshotAt }));
  /** A name that only repeats the environment adds nothing, so it is left out. */
  const showNameNow = $derived(
    showName &&
      name !== undefined &&
      name.trim().toLowerCase() !== environmentLabel(environment).toLowerCase(),
  );
  const tooltip = $derived(name ? `${name} · ${presentation.text}` : presentation.text);
</script>

<span
  class="badge {variant}"
  data-tone={presentation.tone}
  data-environment={environment}
  title={tooltip}
>
  <span class="icon" aria-hidden="true">
    {#if environment === "local"}
      <Laptop size={16} />
    {:else if environment === "sandbox"}
      <FlaskConical size={16} />
    {:else if environment === "productionDump"}
      <Archive size={16} />
    {:else if environment === "production"}
      <Lock size={16} />
    {:else}
      <ShieldQuestionMark size={16} />
    {/if}
  </span>
  {#if showNameNow && name}
    <span class="name">{name}</span>
    <span class="sep" aria-hidden="true">/</span>
    <span class="mirno-sr-only">, </span>
  {/if}
  <span class="env">{presentation.environment}</span>
  <span class="sep" aria-hidden="true">·</span>
  <span class="mirno-sr-only">, </span>
  <span class="perm">{presentation.detail}</span>
</span>

<style>
  .badge {
    /* Keeps the hidden commas inside the badge. Placed against the page they made it scroll. */
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 6px;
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
  .icon {
    display: inline-flex;
  }
  .name {
    color: var(--mirno-ink);
    font-weight: 500;
  }
  .sep {
    opacity: 0.75;
  }
</style>
