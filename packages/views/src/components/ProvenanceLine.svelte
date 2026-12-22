<script lang="ts">
  import { FileCode } from "@lucide/svelte";
  import { formatCount } from "../format/cell";
  import { formatDuration, formatUtc } from "../format/time";

  interface Props {
    version: number;
    /** Connection name, such as "Production". */
    targetName: string;
    /** Target revision the query ran against. */
    revision: number;
    /** RFC 3339 time the result was generated. */
    generatedAt: string;
    elapsedMs?: number | null;
    rows?: number | null;
    /** Where the query came from, for example "Codex" or "You". */
    origin?: string | null;
    /** Timezone and date boundaries, or another note about reading the result. */
    note?: string | null;
    sqlOpen?: boolean;
    onToggleSql?: () => void;
    /** Opens the message that produced this version. */
    onOpenMessage?: (() => void) | undefined;
  }

  let {
    version,
    targetName,
    revision,
    generatedAt,
    elapsedMs = null,
    rows = null,
    origin = null,
    note = null,
    sqlOpen = false,
    onToggleSql,
    onOpenMessage,
  }: Props = $props();
</script>

<div class="line" role="group" aria-label="Where this result came from">
  <span class="item">Version {version}</span>
  <span class="sep" aria-hidden="true">/</span>
  <span class="item">{targetName}, revision {revision}</span>
  <span class="sep" aria-hidden="true">/</span>
  <time class="item" datetime={generatedAt}>{formatUtc(generatedAt)}</time>
  {#if elapsedMs !== null}
    <span class="sep" aria-hidden="true">/</span>
    <span class="item">{formatDuration(elapsedMs)}</span>
  {/if}
  {#if rows !== null}
    <span class="sep" aria-hidden="true">/</span>
    <span class="item">{formatCount(rows)} {rows === 1 ? "row" : "rows"}</span>
  {/if}
  {#if origin}
    <span class="sep" aria-hidden="true">/</span>
    {#if onOpenMessage}
      <button type="button" class="link" onclick={onOpenMessage}>Asked by {origin}</button>
    {:else}
      <span class="item">{origin}</span>
    {/if}
  {/if}
  {#if note}
    <span class="sep" aria-hidden="true">/</span>
    <span class="item">{note}</span>
  {/if}
  {#if onToggleSql}
    <button type="button" class="link sql" aria-expanded={sqlOpen} onclick={onToggleSql}>
      <FileCode size={14} aria-hidden="true" />
      {sqlOpen ? "Hide SQL" : "View SQL"}
    </button>
  {/if}
</div>

<style>
  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 2px 8px;
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
    color: var(--mirno-muted);
    min-height: var(--mirno-hit);
  }
  .sep {
    opacity: 0.7;
  }
  .link {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-height: var(--mirno-hit);
    padding: 0 4px;
    border: 0;
    background: none;
    color: var(--mirno-accent);
    font: inherit;
    font-family: var(--mirno-font-sans);
    font-weight: 600;
    cursor: pointer;
    border-radius: var(--mirno-radius-control);
  }
  .link:hover {
    text-decoration: underline;
  }
  .link:focus-visible {
    outline: var(--mirno-ring) solid var(--mirno-focus);
    outline-offset: 1px;
  }
  .sql {
    margin-left: auto;
  }
</style>
