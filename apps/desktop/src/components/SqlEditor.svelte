<script lang="ts">
  import {
    autocompletion,
    closeBrackets,
    closeCompletion,
    completionKeymap,
  } from "@codemirror/autocomplete";
  import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
  import { sql as sqlSupport } from "@codemirror/lang-sql";
  import { bracketMatching, indentOnInput } from "@codemirror/language";
  import { Compartment, EditorState, Prec } from "@codemirror/state";
  import {
    EditorView,
    drawSelection,
    highlightActiveLine,
    keymap,
    lineNumbers,
    placeholder,
  } from "@codemirror/view";
  import type { Dialect } from "@mirno/contracts";
  import {
    attachEditorHost,
    mirnoEditorTheme,
    mirnoHighlighting,
    sqlCompletion,
    sqlDialect,
  } from "@mirno/views";
  import { onMount } from "svelte";
  import type { EditorKey } from "../lib/commands/commands";
  import type { FocusSignal } from "../lib/focus.svelte";

  interface Props {
    value: string;
    dialect: Dialect;
    schema: Record<string, Record<string, string[]>>;
    defaultSchema?: string | undefined;
    label: string;
    focus: FocusSignal;
    /** Shortcuts that act while the editor has the focus, from the command list. */
    keys: readonly EditorKey[];
    /** A statement is running. Suggestions close when it starts or stops. */
    running?: boolean;
    onChange: (value: string) => void;
    onSelection: (from: number, to: number, head: number) => void;
  }

  let {
    value,
    dialect,
    schema,
    defaultSchema,
    label,
    focus,
    keys,
    running = false,
    onChange,
    onSelection,
  }: Props = $props();

  let host: HTMLDivElement;
  let view: EditorView | undefined;
  const language = new Compartment();
  const describe = new Compartment();
  const suggestions = new Compartment();

  function suggestionExtension() {
    return autocompletion({
      activateOnTyping: true,
      override: [sqlCompletion(dialect, schema, defaultSchema)],
    });
  }

  function languageExtension() {
    return sqlSupport({
      dialect: sqlDialect(dialect),
      upperCaseKeywords: true,
    });
  }

  onMount(() => {
    const run = (action: () => void | Promise<void>) => () => {
      if (view) closeCompletion(view);
      void action();
      return true;
    };
    const mounted = attachEditorHost(host);
    view = new EditorView({
      parent: mounted.parent,
      root: mounted.root,
      state: EditorState.create({
        doc: value,
        extensions: [
          lineNumbers(),
          history(),
          indentOnInput(),
          bracketMatching(),
          closeBrackets(),
          highlightActiveLine(),
          // Run uses the selection, so it stays visible when the focus is elsewhere.
          drawSelection(),
          suggestions.of(suggestionExtension()),
          language.of(languageExtension()),
          describe.of(
            EditorView.contentAttributes.of({ "aria-label": label, "aria-multiline": "true" }),
          ),
          placeholder("Write SQL. Nothing runs until you press Run."),
          mirnoHighlighting,
          mirnoEditorTheme,
          EditorView.theme({
            "&": { height: "100%" },
            ".cm-scroller": { overflow: "auto" },
            ".cm-content": { fontVariantLigatures: "var(--mirno-code-ligatures)" },
          }),
          Prec.highest(
            keymap.of(
              keys.map(({ key, run: action }) => ({
                key,
                run: run(action),
                preventDefault: true,
              })),
            ),
          ),
          keymap.of([...completionKeymap, ...historyKeymap, ...defaultKeymap, indentWithTab]),
          EditorView.domEventHandlers({
            blur: (_event, target) => {
              closeCompletion(target);
            },
          }),
          EditorView.updateListener.of((update) => {
            if (update.docChanged) onChange(update.state.doc.toString());
            if (update.selectionSet || update.docChanged) {
              const main = update.state.selection.main;
              onSelection(main.from, main.to, main.head);
            }
          }),
        ],
      }),
    });
    const main = view.state.selection.main;
    onSelection(main.from, main.to, main.head);
    return () => view?.destroy();
  });

  // Text changed from outside, for example after loading an older version.
  $effect(() => {
    const next = value;
    if (view && view.state.doc.toString() !== next) {
      view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: next } });
    }
  });

  $effect(() => {
    void dialect;
    void schema;
    void defaultSchema;
    view?.dispatch({
      effects: [
        language.reconfigure(languageExtension()),
        suggestions.reconfigure(suggestionExtension()),
      ],
    });
  });

  $effect(() => {
    void running;
    if (view) closeCompletion(view);
  });

  $effect(() => {
    const name = label;
    view?.dispatch({
      effects: describe.reconfigure(
        EditorView.contentAttributes.of({ "aria-label": name, "aria-multiline": "true" }),
      ),
    });
  });

  $effect(() => focus.consume(() => view?.focus()));
</script>

<div class="editor" bind:this={host}></div>

<style>
  .editor {
    height: 100%;
    min-height: 0;
    overflow: hidden;
  }
</style>
