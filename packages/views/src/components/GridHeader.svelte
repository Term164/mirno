<script lang="ts">
  import { ArrowDown, ArrowUp } from "@lucide/svelte";
  import { inert } from "../format/inert";
  import { directionWord } from "../grid/announce";
  import type { GridController } from "../grid/controller.svelte";
  import { MAX_COLUMN_WIDTH, MIN_COLUMN_WIDTH } from "../grid/model";

  interface Props {
    g: GridController;
    /** Columns whose values stand on the right. */
    atEnd: readonly boolean[];
  }

  let { g, atEnd }: Props = $props();

  const v = $derived(g.viewport);
  const sort = $derived(g.arranged.sort);
</script>

<div class="header" role="row" aria-rowindex={1} style:height="{v.headerH}px">
  <div class="gutter head-gutter" role="columnheader" style:width="{v.gutter}px">
    <span class="mirno-sr-only">Row number</span>
  </div>
  <div class="header-cells" role="presentation" style:left="{v.gutter}px">
    {#each { length: v.cols.end - v.cols.first } as _, k (k)}
      {const c = $derived(v.cols.first + k)}
      {const column = $derived(g.columns[c])}
      {const direction = $derived(sort?.col === c ? sort.direction : null)}
      {#if column}
        <div
          class={["hcell", atEnd[c] && "end"]}
          role="columnheader"
          aria-colindex={c + 1}
          aria-sort={direction ? directionWord(direction) : "none"}
          style:left="{v.leftOf(c)}px"
          style:width="{v.widthOf(c)}px"
        >
          <button
            type="button"
            class="hbtn"
            tabindex="-1"
            title="{inert(column.name)} · {inert(column.databaseType)}. Sort {g.arranged.words
              .sorts}."
            onclick={() => g.sortBy(c)}
          >
            <span class="hline">
              <span class="hname">{inert(column.name)}</span>
              {#if direction}
                {const Arrow = $derived(direction === "asc" ? ArrowUp : ArrowDown)}
                <Arrow size={14} aria-hidden="true" />
              {/if}
            </span>
            {#if v.hasTypes}
              <span class="htype">{inert(column.databaseType)}</span>
            {/if}
          </button>
          <div
            class="resize"
            role="separator"
            aria-orientation="vertical"
            aria-label="Resize {inert(column.name)}"
            aria-valuenow={v.widthOf(c)}
            aria-valuemin={MIN_COLUMN_WIDTH}
            aria-valuemax={MAX_COLUMN_WIDTH}
            onpointerdown={(e) => v.startResize(e, c)}
            ondblclick={() => v.fit(c)}
          ></div>
        </div>
      {/if}
    {/each}
  </div>
</div>

<style>
  .header {
    position: absolute;
    left: 0;
    right: 0;
    top: 0;
    background: var(--mirno-header-fill);
    border-bottom: 1px solid var(--mirno-rule);
    z-index: 2;
  }
  .header-cells {
    position: absolute;
    top: 0;
    bottom: 0;
    right: 0;
    overflow: hidden;
  }
  .hcell {
    position: absolute;
    top: 0;
    bottom: 0;
    display: flex;
    align-items: center;
    box-sizing: border-box;
    padding: 0 var(--mirno-space-3);
    font-weight: 600;
    color: var(--mirno-muted);
  }
  .hcell.end {
    justify-content: flex-end;
  }
  .hbtn {
    display: inline-flex;
    flex-direction: column;
    align-items: flex-start;
    justify-content: center;
    max-width: 100%;
    min-height: var(--mirno-hit);
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    font-weight: 600;
    cursor: pointer;
  }
  .hcell.end .hbtn {
    align-items: flex-end;
  }
  .hline {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    max-width: 100%;
    line-height: 18px;
  }
  .hname,
  .htype {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* Quieter than the name: smaller, lighter and in the code face, as the Explorer writes types. */
  .htype {
    font-family: var(--mirno-font-mono);
    font-size: 11px;
    font-weight: 400;
    line-height: 14px;
    min-height: 14px;
  }
  .hbtn:hover {
    color: var(--mirno-ink);
  }
  .resize {
    position: absolute;
    top: 0;
    bottom: 0;
    right: -4px;
    width: 9px;
    cursor: col-resize;
    z-index: 3;
    touch-action: none;
  }
  .resize::after {
    content: "";
    position: absolute;
    left: 4px;
    top: 6px;
    bottom: 6px;
    width: 1px;
    background: var(--mirno-rule);
  }
  .resize:hover::after {
    background: var(--mirno-accent);
    width: 2px;
  }
  .head-gutter {
    background: var(--mirno-header-fill);
    z-index: 3;
  }
</style>
