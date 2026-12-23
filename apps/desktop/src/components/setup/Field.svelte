<script lang="ts">
  import { CircleAlert } from "@lucide/svelte";
  import type { Snippet } from "svelte";

  interface Props {
    id: string;
    label: string;
    hint?: string | undefined;
    error?: string | null | undefined;
    optional?: boolean;
    /** The control, given the id and the description it should carry. */
    children: Snippet<[{ id: string; describedby: string | undefined; invalid: boolean }]>;
    /** A button beside the control, such as Choose file. */
    beside?: Snippet;
  }

  let { id, label, hint, error, optional = false, children, beside }: Props = $props();

  const describedby = $derived(
    [hint ? `${id}-hint` : null, error ? `${id}-error` : null].filter(Boolean).join(" ") ||
      undefined,
  );
</script>

<div class="field">
  <label for={id}>
    {label}{#if optional}{" "}<span class="opt">(optional)</span>{/if}
  </label>
  <div class="control">
    {@render children({ id, describedby, invalid: Boolean(error) })}
    {#if beside}{@render beside()}{/if}
  </div>
  {#if hint}<p id="{id}-hint" class="hint">{hint}</p>{/if}
  {#if error}
    <p id="{id}-error" class="error">
      <CircleAlert size={14} aria-hidden="true" />
      <span>{error}</span>
    </p>
  {/if}
</div>

<style>
  .field {
    display: grid;
    gap: 4px;
    min-width: 0;
  }
  label {
    font-weight: 600;
  }
  .opt {
    color: var(--mirno-muted);
    font-weight: 400;
  }
  .control {
    display: flex;
    gap: var(--mirno-space-2);
    min-width: 0;
  }
  .control > :global(:first-child) {
    flex: 1;
  }
  .hint {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  .error {
    display: flex;
    align-items: flex-start;
    gap: 6px;
    color: var(--mirno-production);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  .error :global(svg) {
    flex: none;
    margin-top: 1px;
  }
</style>
