<script lang="ts">
  import type { ContentStorage } from "@mirno/contracts";
  import { StateNotice } from "@mirno/views";

  interface Props {
    storage: ContentStorage;
    onDismiss: () => void;
  }

  let { storage, onDismiss }: Props = $props();
</script>

{#if storage.kind === "sessionOnly"}
  <div class="notice">
    <StateNotice
      tone="neutral"
      title="Kept until you close Mirno"
      body="{storage.reason} Conversations and SQL are not saved, because they cannot be encrypted."
      compact
    />
  </div>
{:else if storage.kind === "setAside"}
  <div class="notice">
    <StateNotice
      tone="neutral"
      title="Earlier conversations cannot be read"
      body="Their key is gone from the system's credential store. They are kept in {storage.file} in Mirno's data folder. New ones are saved."
      compact
      actions={[{ label: "Dismiss", onclick: onDismiss }]}
    />
  </div>
{/if}

<style>
  .notice {
    margin-bottom: 8px;
    overflow-wrap: anywhere;
  }
</style>
