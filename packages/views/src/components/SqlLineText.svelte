<script lang="ts">
  import type { Dialect } from "@mirno/contracts";
  import { inert } from "../format/inert";
  import { sqlOnOneLine } from "../sql/theme";

  /** SQL on one line, in the colours of the editor but without one. */
  interface Props {
    sql: string;
    /** Null when it is not known any more. The SQL is shown without its colours then. */
    dialect: Dialect | null;
  }

  let { sql, dialect }: Props = $props();
</script>

<code>
  {#each sqlOnOneLine(sql, dialect) as { text, style }, at (at)}<span
      style:color={style?.color}
      style:font-weight={style?.fontWeight}
      style:font-style={style?.fontStyle}
    >
      {inert(text)}
    </span>{/each}
</code>

<style>
  code {
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-code);
  }
</style>
