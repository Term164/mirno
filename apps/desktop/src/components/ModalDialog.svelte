<script lang="ts">
  import { Dialog } from "bits-ui";
  import type { Snippet } from "svelte";

  interface Props {
    open: boolean;
    /** Accessible name when the content has no title of its own. */
    label?: string | undefined;
    /** Adds to the shared look. A dialog sets `--modal-width` and `--modal-top` and what is its own. */
    class?: string;
    /** False when the content has no description, so nothing points at one. */
    described?: boolean;
    children: Snippet;
  }

  let {
    open = $bindable(),
    label,
    class: className = "",
    described = true,
    children,
  }: Props = $props();
</script>

<!-- bits-ui keeps the focus inside while it is open and returns it to what opened it. -->
<Dialog.Root bind:open>
  <Dialog.Portal>
    <Dialog.Overlay class="mirno-overlay" />
    <Dialog.Content
      class="mirno-modal {className}"
      aria-label={label}
      {...described ? {} : { "aria-describedby": undefined }}
    >
      {@render children()}
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>
