<script lang="ts">
  import { Check } from "@lucide/svelte";
  import { TargetBadge } from "@mirno/views";
  import { DropdownMenu } from "bits-ui";
  import { useApp } from "../context";

  /** The connections of the project as choices in a menu, each with what it is. */
  interface Props {
    chosen: string | undefined;
    onChoose: (id: string) => void;
  }

  let { chosen, onChoose }: Props = $props();
  const app = useApp();
</script>

<DropdownMenu.RadioGroup value={chosen ?? ""} onValueChange={onChoose}>
  {#each app.projectConnections as connection (connection.id)}
    <DropdownMenu.RadioItem class="mirno-menu-item" value={connection.id}>
      {#snippet children({ checked })}
        <span class="mirno-menu-check">
          {#if checked}<Check size={14} aria-hidden="true" />{/if}
        </span>
        {connection.name}
        <span class="mirno-menu-meta">
          <TargetBadge
            environment={connection.environment}
            permission={connection.permission}
            snapshotAt={connection.snapshotAt ?? null}
          />
        </span>
      {/snippet}
    </DropdownMenu.RadioItem>
  {/each}
</DropdownMenu.RadioGroup>
