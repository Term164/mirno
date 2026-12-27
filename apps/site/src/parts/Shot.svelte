<script lang="ts">
  import sizes from "../pictures.json";

  interface Props {
    /** A picture that `pnpm screenshots` takes, without its theme. */
    name: "gain" | "map" | "row" | "access" | "review" | "receipt";
    alt: string;
    /** How wide it is drawn above the width of a phone, for the `sizes` of its files. */
    drawn: string;
    /** It has a picture of its own for a phone, taken in a narrow window. */
    narrow?: boolean;
    /** It is on the first screen, so it does not wait. */
    first?: boolean;
    caption: string;
  }

  let { name, alt, drawn, narrow = false, first = false, caption }: Props = $props();

  const PHONE = "(max-width: 767px)";
  const DARK = "(prefers-color-scheme: dark)";

  // Not spread into the picture: Svelte adds an inline handler then, which the content policy stops.
  const { width, height } = $derived(sizes[name]);
  const onPhone = $derived(`${name}-narrow` as keyof typeof sizes);
  const file = (of: keyof typeof sizes, theme: "light" | "dark") => {
    const path = `/pictures/${of}-${theme}`;
    const { width } = sizes[of];
    return `${path}.webp ${width}w, ${path}@2x.webp ${2 * width}w`;
  };
</script>

<figure>
  <picture>
    {#if narrow}
      <source
        media="{PHONE} and {DARK}"
        srcset={file(onPhone, "dark")}
        sizes="100vw"
        {...sizes[onPhone]}
      />
      <source media={PHONE} srcset={file(onPhone, "light")} sizes="100vw" {...sizes[onPhone]} />
    {/if}
    <source media={DARK} srcset={file(name, "dark")} sizes={drawn} {width} {height} />
    <img
      src="/pictures/{name}-light.webp"
      srcset={file(name, "light")}
      sizes={drawn}
      {alt}
      {width}
      {height}
      loading={first ? "eager" : "lazy"}
      fetchpriority={first ? "high" : "auto"}
      decoding="async"
    />
  </picture>
  <figcaption>{caption}</figcaption>
</figure>

<style>
  img {
    display: block;
    width: 100%;
    height: auto;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-frame);
    background: var(--mirno-surface);
  }
  figcaption {
    margin-top: var(--mirno-space-3);
    color: var(--mirno-muted);
    font-size: 15px;
    line-height: 24px;
  }
</style>
