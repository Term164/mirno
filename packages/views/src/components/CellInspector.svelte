<script lang="ts">
  import { X } from "@lucide/svelte";
  import { unknownKind, type Cell, type ResultColumn } from "@mirno/contracts";
  import { displayCell, formatBytes } from "../format/cell";
  import { inert } from "../format/inert";
  import { prettyJson } from "../grid/model";

  interface Props {
    column: ResultColumn;
    cell: Cell | undefined;
    /** What the database has, when the cell was edited. */
    stored?: Cell | undefined;
    /** One-based row number as shown in the grid. */
    row: number;
    onClose: () => void;
  }

  let { column, cell, stored, row, onClose }: Props = $props();

  const body = $derived.by((): { text: string; note: string | null } => {
    if (!cell) return { text: "", note: "This row has not been loaded yet." };
    const kind = cell.t;
    switch (kind) {
      case "null":
        return { text: "NULL", note: "No value. NULL is different from an empty string." };
      case "text":
        if (cell.v === "" && !cell.truncated)
          return { text: "", note: "Empty string, 0 characters. This is not NULL." };
        return {
          text: inert(cell.v),
          note: cell.truncated
            ? `Preview only. The value is ${formatBytes(cell.bytes)} and the rest has not been loaded.`
            : null,
        };
      case "json":
        return { text: inert(prettyJson(cell.v)), note: null };
      case "bytes":
        return {
          text: "",
          note: `Binary value, ${formatBytes(cell.size)}. Binary data is not shown.`,
        };
      case "unsupported":
        return { text: "", note: `The driver cannot show values of type ${inert(cell.type)}.` };
      case "bool":
      case "int":
      case "decimal":
      case "float":
      case "date":
      case "time":
      case "timestamp":
      case "uuid":
        return { text: displayCell(cell).text, note: null };
      default:
        return unknownKind(
          kind,
          { text: "", note: "This window does not know this type of value." },
          "cell",
        );
    }
  });
</script>

<aside class="inspector" aria-label="Value inspector" data-grid-ignore>
  <header>
    <p class="title">
      <strong>{inert(column.name)}</strong>
      <span class="meta">{inert(column.databaseType)} · row {row}</span>
    </p>
    <button
      type="button"
      class="close"
      aria-label="Close inspector"
      title="Close inspector"
      onclick={onClose}
    >
      <X size={16} aria-hidden="true" />
    </button>
  </header>
  {#if stored}
    <p class="note">Edited, not saved. The database has {displayCell(stored).text}</p>
  {/if}
  {#if body.note}<p class="note">{body.note}</p>{/if}
  {#if body.text !== ""}
    <textarea readonly aria-label="Value" rows="6" value={body.text}></textarea>
  {/if}
</aside>

<style>
  .inspector {
    flex: none;
    max-height: 40%;
    display: flex;
    flex-direction: column;
    border-top: 1px solid var(--mirno-rule);
    background: var(--mirno-canvas);
    font-family: var(--mirno-font-sans);
    font-size: var(--mirno-text-ui);
    color: var(--mirno-ink);
    min-height: 0;
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 0 var(--mirno-space-2) 0 var(--mirno-space-3);
    min-height: 32px;
  }
  .title {
    margin: 0;
  }
  .meta {
    margin-left: var(--mirno-space-2);
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    color: var(--mirno-muted);
  }
  .close {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--mirno-row-height);
    height: var(--mirno-row-height);
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-muted);
    cursor: pointer;
  }
  .close:hover {
    background: var(--mirno-hover);
    color: var(--mirno-ink);
  }
  .close:focus-visible,
  textarea:focus-visible {
    outline: var(--mirno-ring) solid var(--mirno-focus);
    outline-offset: 1px;
  }
  .note {
    margin: 0;
    padding: 0 var(--mirno-space-3) var(--mirno-space-2);
    color: var(--mirno-muted);
  }
  textarea {
    box-sizing: border-box;
    width: 100%;
    min-height: 0;
    flex: 1;
    resize: none;
    border: 0;
    background: transparent;
    color: inherit;
    margin: 0;
    padding: var(--mirno-space-2) var(--mirno-space-3) var(--mirno-space-3);
    overflow: auto;
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    line-height: 18px;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>
