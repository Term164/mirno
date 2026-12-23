<script lang="ts">
  import { StateNotice } from "@mirno/views";

  interface Props {
    message: string | undefined;
    onRetry: () => void;
    compact?: boolean;
  }

  let { message, onRetry, compact = false }: Props = $props();
</script>

<StateNotice
  tone="review"
  title="The schema could not be read"
  body={message}
  live="status"
  {compact}
  actions={[{ label: "Try again", onclick: onRetry }]}
/>
