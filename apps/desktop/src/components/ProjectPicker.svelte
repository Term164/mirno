<script lang="ts">
  import { Check, ChevronDown, ChevronRight, Pencil, Plus } from "@lucide/svelte";
  import { DropdownMenu } from "bits-ui";
  import { useApp } from "../context";
  import { useCommands } from "../lib/commands/commands.svelte";
  import ConnectionPicker from "./ConnectionPicker.svelte";

  const app = useApp();
  const commands = useCommands();
  const shownConnection = $derived(app.tabs.active?.connectionOf(app.tabLookup) ?? null);
  /** The tab in front keeps its own database, so the name says what this one is for. */
  const differs = $derived(
    shownConnection !== null && shownConnection !== app.defaultConnection?.id,
  );
</script>

<div class="picker">
  <DropdownMenu.Root>
    <DropdownMenu.Trigger
      class="project-btn"
      aria-label="Project: {app.project?.name ?? 'none'}. Change project"
    >
      <span class="name" title={app.project?.name}>{app.project?.name ?? "No project"}</span>
      <ChevronDown size={14} aria-hidden="true" />
    </DropdownMenu.Trigger>
    <DropdownMenu.Portal>
      <DropdownMenu.Content class="mirno-menu" align="start" sideOffset={4}>
        <DropdownMenu.Group>
          <DropdownMenu.GroupHeading class="mirno-menu-heading">Projects</DropdownMenu.GroupHeading>
          {#each app.projects as project (project.id)}
            <DropdownMenu.Item
              class="mirno-menu-item"
              onSelect={() => void app.selectProject(project.id)}
            >
              <span class="mirno-menu-check">
                {#if project.id === app.projectId}<Check size={14} aria-hidden="true" />{/if}
              </span>
              {project.name}
              {#if project.sampleData}<span class="mirno-menu-meta">Sample data</span>{/if}
            </DropdownMenu.Item>
          {/each}
        </DropdownMenu.Group>
        <DropdownMenu.Separator class="mirno-menu-sep" />
        <DropdownMenu.Item
          class="mirno-menu-item"
          onSelect={() => void commands.get("addConnection").run()}
        >
          <span class="mirno-menu-check"><Plus size={14} aria-hidden="true" /></span>
          Add a connection…
        </DropdownMenu.Item>
        <DropdownMenu.Sub>
          <DropdownMenu.SubTrigger class="mirno-menu-item">
            <span class="mirno-menu-check"><Pencil size={14} aria-hidden="true" /></span>
            Edit a connection
            <span class="arrow"><ChevronRight size={14} aria-hidden="true" /></span>
          </DropdownMenu.SubTrigger>
          <DropdownMenu.SubContent class="mirno-menu" sideOffset={4}>
            {#each app.projectConnections as connection (connection.id)}
              <DropdownMenu.Item
                class="mirno-menu-item"
                disabled={!connection.userDefined}
                onSelect={() =>
                  void app.openSetup({
                    projectId: connection.projectId,
                    connectionId: connection.id,
                  })}
              >
                {connection.name}
                {#if !connection.userDefined}<span class="mirno-menu-meta">Sample</span>{/if}
              </DropdownMenu.Item>
            {:else}
              <p class="mirno-menu-note">This project has no connections.</p>
            {/each}
            {#if app.projectConnections.some((c) => !c.userDefined)}
              <p class="mirno-menu-note">
                Sample connections come with Mirno and cannot be edited.
              </p>
            {/if}
          </DropdownMenu.SubContent>
        </DropdownMenu.Sub>
      </DropdownMenu.Content>
    </DropdownMenu.Portal>
  </DropdownMenu.Root>

  <ConnectionPicker
    connection={app.defaultConnection}
    purpose="Change the current database"
    before={differs ? "New tabs" : undefined}
    stacked
    class="current-database"
  />
</div>

<style>
  .picker {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
  }
  :global(.project-btn) {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-height: var(--mirno-row-height);
    padding: 0 8px;
    margin-left: -8px;
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-ink);
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
    font-weight: 700;
  }
  :global(.project-btn) {
    max-width: calc(100% + 8px);
  }
  .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  :global(.project-btn:hover) {
    background: var(--mirno-hover);
  }
  :global(.connection-pick.current-database) {
    width: 100%;
    min-height: var(--mirno-row-height);
    border-color: var(--mirno-edge);
    background: var(--mirno-surface);
  }
  :global(.connection-pick.current-database > svg) {
    margin-left: auto;
  }
  /* It begins at the edge of the window, which would cut a frame around it. */
  :global(.project-btn:focus-visible) {
    outline-offset: calc(-1 * var(--mirno-ring));
  }
  .arrow {
    display: inline-flex;
    margin-left: auto;
    color: var(--mirno-muted);
  }
</style>
