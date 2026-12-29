<script lang="ts">
  import type { Connection } from "@mirno/contracts";
  import { Check } from "@lucide/svelte";
  import { TargetBadge, counted, inert } from "@mirno/views";
  import { DropdownMenu } from "bits-ui";
  import { useApp } from "../context";
  import { groupByServer } from "../lib/servers";

  /** The connections of the project as choices in a menu, each with what it is. */
  interface Props {
    chosen: string | undefined;
    onChoose: (id: string) => void;
  }

  let { chosen, onChoose }: Props = $props();
  const app = useApp();
  const groups = $derived(groupByServer(app.projectConnections));
</script>

{#snippet choices(connections: Connection[])}
  {#each connections as connection (connection.id)}
    <DropdownMenu.RadioItem class="mirno-menu-item" value={connection.id}>
      {#snippet children({ checked })}
        <span class="mirno-menu-check">
          {#if checked}<Check size={14} aria-hidden="true" />{/if}
        </span>
        {connection.name}
        <span class="mirno-menu-meta">
          {#if connection.missing}Not on the server{/if}
          <TargetBadge
            environment={connection.environment}
            permission={connection.permission}
            snapshotAt={connection.snapshotAt ?? null}
          />
        </span>
      {/snippet}
    </DropdownMenu.RadioItem>
  {/each}
{/snippet}

<DropdownMenu.RadioGroup value={chosen ?? ""} onValueChange={onChoose}>
  {#each groups as group (group.id)}
    {#if group.server !== null}
      <DropdownMenu.Group>
        <DropdownMenu.GroupHeading class="mirno-menu-heading">
          {inert(group.server)}{#if group.news > 0}
            · {counted(group.news, "new database", "new databases")}{/if}
        </DropdownMenu.GroupHeading>
        {@render choices(group.connections)}
      </DropdownMenu.Group>
    {:else}
      {@render choices(group.connections)}
    {/if}
  {/each}
</DropdownMenu.RadioGroup>
