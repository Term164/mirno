<script lang="ts">
  import { EditorState } from "@codemirror/state";
  import { EditorView, lineNumbers } from "@codemirror/view";
  import type { Dialect } from "@mirno/contracts";
  import { onMount } from "svelte";
  import { attachEditorHost } from "../sql/shadow";
  import { dialectLabel, mirnoEditorTheme, mirnoHighlighting, sqlLanguage } from "../sql/theme";

  interface Props {
    sql: string;
    dialect: Dialect;
    /** Accessible name, such as "SQL for version 2". */
    label?: string;
    lineNumbers?: boolean;
    showDialect?: boolean;
  }

  let {
    sql,
    dialect,
    label = "SQL",
    lineNumbers: withNumbers = true,
    showDialect = false,
  }: Props = $props();

  let host: HTMLDivElement;
  let view: EditorView | undefined;

  function extensions() {
    return [
      EditorState.readOnly.of(true),
      EditorView.editable.of(true),
      EditorView.lineWrapping,
      EditorView.contentAttributes.of({ "aria-label": label, "aria-readonly": "true" }),
      ...(withNumbers ? [lineNumbers()] : []),
      sqlLanguage(dialect),
      mirnoHighlighting,
      mirnoEditorTheme,
    ];
  }

  onMount(() => {
    const mounted = attachEditorHost(host);
    view = new EditorView({
      parent: mounted.parent,
      root: mounted.root,
      state: EditorState.create({ doc: sql, extensions: extensions() }),
    });
    return () => view?.destroy();
  });

  $effect(() => {
    const next = sql;
    const current = dialect;
    const name = label;
    const numbers = withNumbers;
    void current;
    void name;
    void numbers;
    if (!view) return;
    // Rebuild so a new dialect, label or gutter takes effect with the new text.
    view.setState(EditorState.create({ doc: next, extensions: extensions() }));
  });
</script>

<div class="sql">
  {#if showDialect}<p class="dialect">
      SQL <span aria-hidden="true">/</span>
      {dialectLabel(dialect)}
    </p>{/if}
  <div bind:this={host} class="host"></div>
</div>

<style>
  .sql {
    min-width: 0;
  }
  .dialect {
    margin: 0 0 4px;
    padding: 0 12px;
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
    color: var(--mirno-muted);
  }
  .host {
    min-width: 0;
  }
</style>
