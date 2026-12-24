<script lang="ts">
  import { Check, ChevronDown, ChevronRight, Pencil, Plus } from "@lucide/svelte";
  import { DropdownMenu } from "bits-ui";
  import { presentTarget, TargetBadge } from "@mirno/views";
  import { useApp } from "../context";
  import { useCommands } from "../lib/commands/commands.svelte";

  const app = useApp();
  const commands = useCommands();
  const defaultConnection = $derived(app.defaultConnection);
  const shownConnection = $derived(app.tabs.active?.connectionOf(app.tabLookup) ?? null);
  /** Coloured only when a new tab would start somewhere else than the tab in front. */
  const defaultTone = $derived(
    defaultConnection && shownConnection !== null && shownConnection !== defaultConnection.id
      ? presentTarget(defaultConnection).tone
      : null,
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
              <span class="check">
                {#if project.id === app.projectId}<Check size={14} aria-hidden="true" />{/if}
              </span>
              {project.name}
              {#if project.sampleData}<span class="meta">Sample data</span>{/if}
            </DropdownMenu.Item>
          {/each}
        </DropdownMenu.Group>
        <DropdownMenu.Separator class="mirno-menu-sep" />
        <DropdownMenu.Item
          class="mirno-menu-item"
          onSelect={() => void commands.get("addConnection").run()}
        >
          <span class="check"><Plus size={14} aria-hidden="true" /></span>
          Add a connection…
        </DropdownMenu.Item>
        <DropdownMenu.Sub>
          <DropdownMenu.SubTrigger class="mirno-menu-item">
            <span class="check"><Pencil size={14} aria-hidden="true" /></span>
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
                {#if !connection.userDefined}<span class="meta">Sample</span>{/if}
              </DropdownMenu.Item>
            {:else}
              <p class="menu-note">This project has no connections.</p>
            {/each}
            {#if app.projectConnections.some((c) => !c.userDefined)}
              <p class="menu-note">Sample connections come with Mirno and cannot be edited.</p>
            {/if}
          </DropdownMenu.SubContent>
        </DropdownMenu.Sub>
      </DropdownMenu.Content>
    </DropdownMenu.Portal>
  </DropdownMenu.Root>

  <DropdownMenu.Root>
    <DropdownMenu.Trigger
      class="newtabs-btn"
      data-tone={defaultTone}
      disabled={app.projectConnections.length === 0}
      title={defaultConnection?.name}
      aria-label="New tabs · {defaultConnection?.name ??
        'none'}. Change the connection for new tabs"
    >
      New tabs · {defaultConnection?.name ?? "none"}
    </DropdownMenu.Trigger>
    <DropdownMenu.Portal>
      <DropdownMenu.Content class="mirno-menu" align="start" sideOffset={4}>
        <DropdownMenu.Group>
          <DropdownMenu.GroupHeading class="mirno-menu-heading">
            New tabs start on
          </DropdownMenu.GroupHeading>
          {#each app.projectConnections as connection (connection.id)}
            <DropdownMenu.Item
              class="mirno-menu-item"
              onSelect={() => void app.setDefaultConnection(connection.id)}
            >
              <span class="check">
                {#if connection.id === defaultConnection?.id}<Check
                    size={14}
                    aria-hidden="true"
                  />{/if}
              </span>
              {connection.name}
              <span class="meta">
                <TargetBadge
                  environment={connection.environment}
                  permission={connection.permission}
                  snapshotAt={connection.snapshotAt ?? null}
                />
              </span>
            </DropdownMenu.Item>
          {/each}
        </DropdownMenu.Group>
        <p class="menu-note">Open tabs keep the connection they started on.</p>
      </DropdownMenu.Content>
    </DropdownMenu.Portal>
  </DropdownMenu.Root>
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
  :global(.project-btn),
  :global(.newtabs-btn) {
    max-width: calc(100% + 8px);
  }
  :global(.newtabs-btn),
  .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  :global(.project-btn:hover) {
    background: var(--mirno-hover);
  }
  :global(.newtabs-btn) {
    min-height: var(--mirno-hit);
    padding: 0 8px;
    margin-left: -8px;
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-muted);
    font-weight: 500;
  }
  :global(.newtabs-btn[data-tone="accent"]) {
    color: var(--mirno-accent);
  }
  :global(.newtabs-btn[data-tone="info"]) {
    color: var(--mirno-info);
  }
  :global(.newtabs-btn[data-tone="review"]) {
    color: var(--mirno-review);
  }
  :global(.newtabs-btn[data-tone="production"]) {
    color: var(--mirno-production);
  }
  :global(.newtabs-btn:hover:not(:disabled)) {
    background: var(--mirno-hover);
    text-decoration: underline;
  }
  :global(.newtabs-btn:disabled) {
    color: var(--mirno-muted);
    cursor: not-allowed;
  }
  /* These buttons begin at the edge of the window, which would cut a frame around them. */
  :global(.project-btn:focus-visible),
  :global(.newtabs-btn:focus-visible) {
    outline-offset: calc(-1 * var(--mirno-ring));
  }
  .arrow {
    display: inline-flex;
    margin-left: auto;
    color: var(--mirno-muted);
  }
  .check {
    display: inline-flex;
    width: 14px;
    color: var(--mirno-accent);
  }
  .meta {
    margin-left: auto;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .menu-note {
    padding: 4px 8px 6px;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
    border-top: 1px solid var(--mirno-rule);
    margin-top: 4px;
  }
</style>
