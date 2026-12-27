<script lang="ts">
  import { untrack } from "svelte";
  import { provideApp, provideUi } from "../../context";
  import type { AppState } from "../state/app.svelte";
  import { UiState } from "../state/ui.svelte";
  import AccessCard from "../../components/AccessCard.svelte";

  let { app, requestId }: { app: AppState; requestId: string } = $props();
  // The app never changes for the life of the harness.
  untrack(() => {
    provideApp(app);
    provideUi(new UiState(app));
  });
  const card = $derived(app.access.get(requestId));
</script>

{#if card}<AccessCard {card} />{/if}
