<script lang="ts">
  import { EditorState } from "@codemirror/state";
  import { EditorView, lineNumbers } from "@codemirror/view";
  import type { Dialect } from "@mirno/contracts";
  import { onMount } from "svelte";
  import { attachEditorHost } from "../sql/shadow";
  import { mirnoEditorTheme, mirnoHighlighting, sqlLanguage } from "../sql/theme";

  interface Props {
    sql: string;
    /** Null when it is not known any more. The SQL is shown without its colours then. */
    dialect: Dialect | null;
    /** Accessible name, such as "SQL for version 2". */
    label?: string;
  }

  let { sql, dialect, label = "SQL" }: Props = $props();

  let host: HTMLDivElement;
  let view: EditorView | undefined;

  function extensions() {
    return [
      EditorState.readOnly.of(true),
      EditorView.editable.of(true),
      EditorView.lineWrapping,
      EditorView.contentAttributes.of({ "aria-label": label, "aria-readonly": "true" }),
      lineNumbers(),
      dialect ? sqlLanguage(dialect) : [],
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
    void current;
    void name;
    if (!view) return;
    // Rebuild so a new dialect or label takes effect with the new text.
    view.setState(EditorState.create({ doc: next, extensions: extensions() }));
  });
</script>

<div class="sql">
  <div bind:this={host} class="host"></div>
</div>

<style>
  .sql {
    min-width: 0;
  }
  .host {
    min-width: 0;
  }
</style>
