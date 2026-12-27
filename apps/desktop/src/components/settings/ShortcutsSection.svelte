<script lang="ts">
  import { keyHelpLines } from "@mirno/views";
  import { useCommands } from "../../lib/commands/commands.svelte";

  const commands = useCommands();
  const withKeys = $derived(commands.all.filter((command) => command.shortcutLabel !== null));
  const elsewhere = [
    "In the Explorer, arrow keys move and open. Enter shows the rows of a table.",
    "On a tab, Delete closes it and F2 renames it.",
  ];
</script>

<section aria-labelledby="keys-window">
  <h3 id="keys-window">In the window</h3>
  <dl>
    {#each withKeys as command (command.name)}
      <dt>{command.label}</dt>
      <dd><kbd>{command.shortcutLabel}</kbd></dd>
    {/each}
  </dl>
</section>
<section aria-labelledby="keys-grid">
  <h3 id="keys-grid">In a result</h3>
  <ul>
    {#each keyHelpLines({ editing: true, following: true }) as line (line)}<li>{line}</li>{/each}
  </ul>
</section>
<section aria-labelledby="keys-other">
  <h3 id="keys-other">Elsewhere</h3>
  <ul>
    {#each elsewhere as line (line)}<li>{line}</li>{/each}
  </ul>
</section>

<style>
  section + section {
    margin-top: var(--mirno-space-4);
  }
  h3 {
    margin: 0 0 8px;
    font-size: var(--mirno-text-ui);
    font-weight: 600;
  }
  dl {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: 6px 16px;
    margin: 0;
  }
  dd {
    margin: 0;
    text-align: right;
  }
  kbd {
    padding: 1px 6px;
    border: 1px solid var(--mirno-edge);
    border-radius: 3px;
    color: var(--mirno-muted);
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
  }
  ul {
    margin: 0;
    padding-left: 18px;
    color: var(--mirno-muted);
  }
  li + li {
    margin-top: 4px;
  }
</style>
