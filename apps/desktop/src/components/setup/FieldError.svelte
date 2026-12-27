<script lang="ts">
  import { CircleAlert } from "@lucide/svelte";

  interface Props {
    /** What the field names in `aria-describedby`. */
    id?: string;
    message: string;
  }

  let { id, message }: Props = $props();
</script>

<p {id} class="s-note error">
  <CircleAlert size={14} aria-hidden="true" />
  <span>{message}</span>
</p>
