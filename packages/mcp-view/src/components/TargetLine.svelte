<script lang="ts">
  import type { ViewTarget } from "@mirno/contracts";
  import { inert, presentTarget, repeatsEnvironment } from "@mirno/views/plain";
  import { TargetIcon } from "@mirno/views/light";

  let { target, sample }: { target: ViewTarget; sample: boolean } = $props();

  const shown = $derived(presentTarget(target));
  // The connection name is shown unless it only repeats the environment.
  const name = $derived(
    [target.project, repeatsEnvironment(target.environment, target.name) ? null : target.name]
      .filter((part): part is string => part !== null && part !== "")
      .map(inert)
      .join(" / "),
  );
</script>

<div class="line">
  <span class="target" data-tone={shown.tone}>
    <TargetIcon environment={target.environment} />
    <span class="text">{shown.text}</span>
  </span>
  {#if name !== ""}
    <span class="name">{name}</span>
  {/if}
  {#if sample}
    <span class="sample">Sample data</span>
  {/if}
</div>

<style>
  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--mirno-space-1) var(--mirno-space-2);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  .target {
    display: inline-flex;
    align-items: center;
    gap: var(--mirno-space-1);
    padding: 2px var(--mirno-space-2) 2px 6px;
    border: 1px solid currentColor;
    border-radius: var(--mirno-radius-control);
    font-weight: 600;
    white-space: nowrap;
  }
  .target[data-tone="production"] {
    color: var(--mirno-production);
    background: var(--mirno-production-wash);
  }
  .target[data-tone="accent"] {
    color: var(--mirno-accent);
    background: var(--mirno-accent-wash);
  }
  .target[data-tone="info"] {
    color: var(--mirno-info);
    background: var(--mirno-info-wash);
  }
  .target[data-tone="review"] {
    color: var(--mirno-review);
    background: var(--mirno-review-wash);
  }
  .name {
    color: var(--mirno-muted);
    overflow-wrap: anywhere;
  }
  .sample {
    margin-left: auto;
    padding: 1px var(--mirno-space-2);
    border: 1px dashed var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    color: var(--mirno-muted);
    white-space: nowrap;
  }
</style>
