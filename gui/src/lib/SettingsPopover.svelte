<script lang="ts">
  // Gear button that reveals extra settings in a small panel below it.
  import type { Snippet } from "svelte";

  interface Props {
    /** Tooltip and accessible name of the gear button. */
    label: string;
    children: Snippet;
  }

  let { label, children }: Props = $props();

  let open = $state(false);
  let root: HTMLDivElement;

  function outside(e: PointerEvent) {
    if (open && !root.contains(e.target as Node)) open = false;
  }

  function keydown(e: KeyboardEvent) {
    if (open && e.key === "Escape") open = false;
  }
</script>

<svelte:window onpointerdown={outside} onkeydown={keydown} />

<div class="settings" bind:this={root}>
  <button
    class="gear"
    class:open
    title={label}
    aria-label={label}
    aria-expanded={open}
    onclick={() => (open = !open)}
  >
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <path
        d="M6.9 1.5h2.2l.35 1.8c.45.15.86.39 1.22.7l1.73-.6 1.1 1.9-1.38 1.2a4.6 4.6 0 0 1 0 1.4l1.38 1.2-1.1 1.9-1.73-.6c-.36.31-.77.55-1.22.7l-.35 1.8H6.9l-.35-1.8a3.7 3.7 0 0 1-1.22-.7l-1.73.6-1.1-1.9 1.38-1.2a4.6 4.6 0 0 1 0-1.4L2.5 5.3l1.1-1.9 1.73.6c.36-.31.77-.55 1.22-.7z"
      />
      <circle cx="8" cy="8" r="2" />
    </svg>
  </button>
  {#if open}
    <div class="panel">
      {@render children()}
    </div>
  {/if}
</div>

<style>
  .settings {
    position: relative;
  }

  .gear {
    width: 30px;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0;
  }

  .gear.open {
    border-color: var(--accent);
  }

  svg {
    width: 15px;
    height: 15px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.2;
    stroke-linejoin: round;
  }

  .panel {
    position: absolute;
    top: calc(100% + 4px);
    left: 0;
    z-index: 10;
    display: flex;
    gap: 12px;
    padding: 10px 12px;
    background: var(--panel-2);
    border: 1px solid var(--border);
    border-radius: 6px;
    box-shadow: 0 6px 18px rgba(0, 0, 0, 0.45);
  }
</style>
