<script lang="ts">
  import { provideApp } from "../../context";
  import type { AppState } from "../state/app.svelte";
  import AccessCard from "../../components/AccessCard.svelte";

  let { app, requestId }: { app: AppState; requestId: string } = $props();
  // The app never changes for the life of the harness.
  // svelte-ignore state_referenced_locally
  provideApp(app);
  const card = $derived(app.access.get(requestId));
</script>

{#if card}<AccessCard {card} />{/if}
