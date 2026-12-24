<script lang="ts">
  import { PanelLeft } from "@lucide/svelte";
  import { Mark } from "@mirno/views";
  import { useCommands } from "../lib/commands/commands.svelte";
  import IconButton from "./IconButton.svelte";

  /** Whether the project pane shows over the work. */
  let { railOpen }: { railOpen: boolean } = $props();

  const commands = useCommands();
  const toggleRail = $derived(commands.get("toggleRail"));
</script>

<!-- The way back to a collapsed project pane, at the start of whatever has the window. -->
<IconButton
  icon={PanelLeft}
  label="Show project pane"
  shortcut={toggleRail.shortcutLabel ?? undefined}
  expanded={railOpen}
  onclick={() => void toggleRail.run()}
/>
<Mark size={20} />
