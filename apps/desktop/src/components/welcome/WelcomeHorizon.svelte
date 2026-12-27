<!-- The sun of the mark comes up over a line across the window, once. -->
<div class="horizon" aria-hidden="true">
  <span></span>
  <svg viewBox="0 0 200 100" focusable="false">
    <path d="M0 100a100 100 0 0 1 200 0Z" fill="var(--mirno-sun)" />
  </svg>
  <span class="after"></span>
</div>

<style>
  .horizon {
    display: flex;
    align-items: flex-end;
    gap: var(--mirno-space-4);
  }
  span {
    flex: 1;
    height: 2px;
    background: var(--mirno-ink);
  }
  .after {
    flex: 0 1 22%;
  }
  svg {
    flex: none;
    display: block;
    width: clamp(96px, 18vw, 200px);
    height: auto;
    overflow: hidden;
  }
  path {
    animation: rise var(--mirno-duration-rise) var(--mirno-ease) backwards;
  }
  @keyframes rise {
    from {
      transform: translateY(48px);
      opacity: 0;
    }
  }
</style>
