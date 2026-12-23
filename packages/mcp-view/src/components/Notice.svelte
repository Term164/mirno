<script lang="ts">
  import { inert } from "@mirno/views/plain";

  let {
    tone,
    title,
    text,
    code,
  }: { tone: "production" | "review" | "info"; title: string; text: string; code: string | null } =
    $props();
</script>

<section class="notice" data-tone={tone} role={tone === "production" ? "alert" : "status"}>
  <h1>{title}</h1>
  {#if text !== ""}
    <p>{inert(text)}</p>
  {/if}
  {#if code !== null}
    <p class="code">{inert(code)}</p>
  {/if}
</section>

<style>
  .notice {
    margin: var(--mirno-space-3);
    padding: var(--mirno-space-3);
    border: 1px solid var(--mirno-rule);
    border-left-width: 3px;
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
  }
  .notice[data-tone="production"] {
    border-left-color: var(--mirno-production);
  }
  .notice[data-tone="review"] {
    border-left-color: var(--mirno-review);
  }
  .notice[data-tone="info"] {
    border-left-color: var(--mirno-info);
  }
  h1 {
    margin: 0;
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
  }
  p {
    margin: var(--mirno-space-1) 0 0;
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
    overflow-wrap: anywhere;
  }
  .code {
    color: var(--mirno-muted);
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
  }
</style>
