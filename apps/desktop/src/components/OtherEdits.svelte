<script lang="ts">
  import { Pencil } from "@lucide/svelte";
  import { useApp } from "../context";
  import type { QueryTab } from "../lib/state/tabs.svelte";

  interface Props {
    tab: QueryTab;
  }

  let { tab }: Props = $props();
  const app = useApp();

  /** Running a query again shows a new version. The edits stay with the rows they were made on. */
  const others = $derived(tab.editedVersions.filter((one) => one.version !== tab.activeVersion));
</script>

{#each others as { version, text } (version)}
  <p>
    <Pencil size={14} aria-hidden="true" />
    Version {version} has {text}.
    <button type="button" class="m-btn" onclick={() => app.runner.selectVersion(tab, version)}>
      Show version {version}
    </button>
  </p>
{/each}

<style>
  p {
    flex: none;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    margin: 0 8px;
    padding: var(--mirno-space-1) var(--mirno-space-3);
    border-bottom: 1px solid var(--mirno-rule);
    background: var(--mirno-review-wash);
  }
</style>
