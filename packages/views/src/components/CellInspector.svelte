<script lang="ts">
  import { Check, Copy, X } from "@lucide/svelte";
  import { defaults, unknownKind, type Cell, type ResultColumn } from "@mirno/contracts";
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
    /**
     * Fetches the whole value of a cell that arrived as a preview. Without it the preview is all
     * there is, and the inspector says so.
     */
    loadFull?: (() => Promise<string>) | undefined;
    onClose: () => void;
  }

  let { column, cell, stored, row, loadFull = undefined, onClose }: Props = $props();

  type Full =
    | { status: "idle" }
    | { status: "loading" }
    | { status: "ready"; text: string }
    | { status: "error"; message: string };

  /** The whole value, once asked for. It belongs to one cell and goes when another is shown. */
  let full = $state.raw<{ of: Cell | undefined; state: Full }>({
    of: undefined,
    state: { status: "idle" },
  });
  const fullState = $derived<Full>(full.of === cell ? full.state : { status: "idle" });

  const truncated = $derived(cell?.t === "text" && cell.truncated);

  /** Text that is a JSON object or list reads better indented, whatever the column is called. */
  function looksLikeJson(text: string): boolean {
    const first = text.trimStart()[0];
    if (first !== "{" && first !== "[") return false;
    try {
      JSON.parse(text);
      return true;
    } catch {
      return false;
    }
  }

  /** `raw` is the value as stored, which is what Copy takes. `text` is how it is shown. */
  const body = $derived.by((): { text: string; raw: string | null; note: string | null } => {
    if (!cell) return { text: "", raw: null, note: "This row has not been loaded yet." };
    const kind = cell.t;
    switch (kind) {
      case "null":
        return {
          text: "NULL",
          raw: null,
          note: "No value. NULL is different from an empty string.",
        };
      case "text": {
        if (cell.v === "" && !cell.truncated)
          return { text: "", raw: "", note: "Empty string, 0 characters. This is not NULL." };
        if (fullState.status === "ready") {
          const whole = fullState.text;
          const json = looksLikeJson(whole);
          return {
            text: inert(json ? prettyJson(whole) : whole),
            raw: whole,
            note: `The full value, ${formatBytes(cell.bytes)}.${json ? " Shown indented." : ""}`,
          };
        }
        if (cell.truncated) {
          return {
            text: inert(cell.v),
            raw: cell.v,
            note: `Preview only. The value is ${formatBytes(cell.bytes)} and the rest has not been loaded.`,
          };
        }
        const json = looksLikeJson(cell.v);
        return {
          text: inert(json ? prettyJson(cell.v) : cell.v),
          raw: cell.v,
          note: json ? "JSON text, shown indented. Copy takes it as stored." : null,
        };
      }
      case "json":
        return { text: inert(prettyJson(cell.v)), raw: cell.v, note: null };
      case "bytes":
        return {
          text: "",
          raw: null,
          note: `Binary value, ${formatBytes(cell.size)}. Binary data is not shown.`,
        };
      case "unsupported":
        return {
          text: "",
          raw: null,
          note: `The driver cannot show values of type ${inert(cell.type)}.`,
        };
      case "bool":
      case "int":
      case "decimal":
      case "float":
      case "date":
      case "time":
      case "timestamp":
      case "uuid": {
        const { text } = displayCell(cell);
        return { text, raw: text, note: null };
      }
      default:
        return unknownKind(
          kind,
          { text: "", raw: null, note: "This window does not know this type of value." },
          "cell",
        );
    }
  });

  async function load(): Promise<void> {
    if (!loadFull) return;
    const of = cell;
    full = { of, state: { status: "loading" } };
    try {
      const text = await loadFull();
      if (full.of === of) full = { of, state: { status: "ready", text } };
    } catch (error) {
      const message =
        error instanceof Object && "message" in error && typeof error.message === "string"
          ? error.message
          : "The full value could not be loaded.";
      if (full.of === of) full = { of, state: { status: "error", message } };
    }
  }

  /** What Copy answered, and for which text. A new value shows the plain button again. */
  let copied = $state.raw<{ of: string; ok: boolean } | null>(null);
  let copyTimer: ReturnType<typeof setTimeout> | undefined;
  $effect(() => () => clearTimeout(copyTimer));
  const copyAnswer = $derived(copied !== null && copied.of === body.raw ? copied : null);
  const previewOnly = $derived(truncated && fullState.status !== "ready");

  async function copy(): Promise<void> {
    const text = body.raw;
    if (text === null) return;
    let ok = true;
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      ok = false;
    }
    copied = { of: text, ok };
    clearTimeout(copyTimer);
    copyTimer = setTimeout(() => (copied = null), defaults.grid.noticeMs);
  }
</script>

<aside class="inspector" aria-label="Value inspector" data-grid-ignore>
  <header>
    <p class="title">
      <strong>{inert(column.name)}</strong>
      <span class="meta">{inert(column.databaseType)} · row {row}</span>
    </p>
    <div class="actions">
      {#if previewOnly && loadFull}
        <button
          type="button"
          class="act"
          disabled={fullState.status === "loading"}
          onclick={() => void load()}
        >
          {fullState.status === "loading"
            ? "Loading the full value"
            : fullState.status === "error"
              ? "Try again"
              : "Load full value"}
        </button>
      {/if}
      {#if body.raw !== null}
        <button
          type="button"
          class="act"
          title={previewOnly
            ? "Copies the preview. The rest of the value has not been loaded."
            : "Copies the value as it is stored."}
          onclick={() => void copy()}
        >
          {#if copyAnswer?.ok}
            <Check size={14} aria-hidden="true" /> Copied
          {:else}
            <Copy size={14} aria-hidden="true" /> {previewOnly ? "Copy preview" : "Copy"}
          {/if}
        </button>
      {/if}
      <button
        type="button"
        class="close"
        aria-label="Close inspector"
        title="Close inspector"
        onclick={onClose}
      >
        <X size={16} aria-hidden="true" />
      </button>
    </div>
  </header>
  <p class="mirno-sr-only" role="status">
    {copyAnswer ? (copyAnswer.ok ? "Copied." : "The browser did not allow copying.") : ""}
    {fullState.status === "loading" ? "Loading the full value." : ""}
    {fullState.status === "ready" ? "The full value is shown." : ""}
  </p>
  {#if copyAnswer && !copyAnswer.ok}
    <p class="note">The browser did not allow copying.</p>
  {/if}
  {#if stored}
    <p class="note">Edited, not saved. The database has {displayCell(stored).text}</p>
  {/if}
  {#if fullState.status === "error"}
    <p class="note problem" role="alert">
      The full value was not loaded. {fullState.message}
    </p>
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
    gap: var(--mirno-space-3);
    padding: 0 var(--mirno-space-2) 0 var(--mirno-space-3);
    min-height: 32px;
  }
  .title {
    margin: 0;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .actions {
    display: flex;
    flex: none;
    align-items: center;
    gap: var(--mirno-space-2);
  }
  .act {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: var(--mirno-hit);
    padding: 0 var(--mirno-space-2);
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    color: var(--mirno-ink);
    font: inherit;
    white-space: nowrap;
    cursor: pointer;
  }
  .act:disabled {
    border-style: dashed;
    color: var(--mirno-muted);
    cursor: progress;
  }
  .act:hover:not(:disabled) {
    background: var(--mirno-hover);
  }
  .problem {
    color: var(--mirno-production);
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
  .act:focus-visible,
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
