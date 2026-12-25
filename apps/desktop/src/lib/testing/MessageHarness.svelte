<script lang="ts">
  import MessageView from "../../components/MessageView.svelte";
  import { provideApp, provideUi } from "../../context";
  import type { AppState } from "../state/app.svelte";
  import type { UiMessage } from "../state/conversation.svelte";
  import { UiState } from "../state/ui.svelte";

  /** One message with the state of a window around it. */
  let {
    app,
    message,
    place,
  }: { app: AppState; message: UiMessage; place: "conversation" | "tab" } = $props();
  // svelte-ignore state_referenced_locally
  provideApp(app);
  // svelte-ignore state_referenced_locally
  provideUi(new UiState(app));
</script>

<MessageView {message} {place} />
