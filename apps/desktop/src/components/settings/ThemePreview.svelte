<script lang="ts">
  import { themeProperties, type Theme } from "@mirno/views";

  interface Props {
    theme: Theme;
  }

  let { theme }: Props = $props();

  // The theme's own properties on this element, so everything inside is drawn with the tokens
  // that the window would use, and with the washes the style sheet mixes from them.
  const properties = $derived(
    Object.entries(themeProperties(theme))
      .map(([name, value]) => `${name}:${value}`)
      .join(";"),
  );
</script>

<!-- A picture of the window in small. The name beside it says which theme it is. -->
<span class="preview" data-theme={theme.kind} style={properties} aria-hidden="true">
  <span class="rail">
    <i class="line"></i>
    <i class="line chosen"></i>
    <i class="line short"></i>
  </span>
  <span class="surface">
    <span class="row">
      <b class="ink">Aa</b>
      <i class="target production"></i>
      <i class="target review"></i>
      <i class="target info"></i>
      <i class="target success"></i>
    </span>
    <span class="row code">
      <i class="word keyword"></i>
      <i class="word type"></i>
      <i class="word string"></i>
      <i class="word number"></i>
    </span>
    <span class="row">
      <i class="word muted"></i>
      <i class="button"></i>
    </span>
  </span>
</span>

<style>
  .preview {
    display: grid;
    flex: none;
    grid-template-columns: 23px 1fr;
    width: 80px;
    height: 48px;
    overflow: hidden;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-canvas);
    color: var(--mirno-ink);
  }
  .rail {
    display: grid;
    align-content: start;
    gap: 4px;
    padding: 6px 4px;
    border-right: 1px solid var(--mirno-rule);
    background: var(--mirno-rail);
  }
  .surface {
    display: grid;
    align-content: space-between;
    padding: 3px 5px 5px;
    background: var(--mirno-surface);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 3px;
    min-width: 0;
  }
  i {
    display: block;
    flex: none;
  }
  .line {
    height: 4px;
    border-radius: 2px;
    background: var(--mirno-muted);
  }
  /* A chosen row: the selection, with a line of ink on it. */
  .line.chosen {
    height: 10px;
    margin: -1px -2px;
    border: 3px solid var(--mirno-selected);
    background: var(--mirno-ink);
  }
  .line.short {
    width: 60%;
  }
  .ink {
    margin-right: auto;
    font-family: var(--mirno-font-sans);
    font-size: 10px;
    font-weight: 700;
    line-height: 11px;
  }
  .target {
    width: 5px;
    height: 5px;
    border-radius: 50%;
  }
  .production {
    background: var(--mirno-production);
  }
  .review {
    background: var(--mirno-review);
  }
  .info {
    background: var(--mirno-info);
  }
  .success {
    background: var(--mirno-success);
  }
  .word {
    width: 8px;
    height: 4px;
    border-radius: 2px;
  }
  .keyword {
    width: 12px;
    background: var(--mirno-syntax-keyword);
  }
  .type {
    width: 6px;
    background: var(--mirno-syntax-type);
  }
  .string {
    background: var(--mirno-syntax-string);
  }
  .number {
    width: 5px;
    background: var(--mirno-syntax-number);
  }
  .muted {
    width: 16px;
    margin-right: auto;
    background: var(--mirno-muted);
  }
  .button {
    width: 16px;
    height: 8px;
    border-radius: 2px;
    background: var(--mirno-accent);
  }
</style>
