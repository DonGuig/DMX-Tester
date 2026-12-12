<script lang="ts">
  // Icon button at the left of a window's top strip that opens a new input
  // or output window, or the Third-Party Licenses window.
  import { invoke } from "@tauri-apps/api/core";

  let open = $state(false);
  let error = $state<string | null>(null);
  let root: HTMLDivElement;

  async function create(kind: "input" | "output") {
    open = false;
    try {
      error = null;
      await invoke("open_window", { kind });
    } catch (e) {
      error = String(e);
    }
  }

  async function showLicenses() {
    open = false;
    try {
      error = null;
      await invoke("open_licenses");
    } catch (e) {
      error = String(e);
    }
  }

  function outside(e: PointerEvent) {
    if (open && !root.contains(e.target as Node)) open = false;
  }

  function keydown(e: KeyboardEvent) {
    if (open && e.key === "Escape") open = false;
  }
</script>

<svelte:window onpointerdown={outside} onkeydown={keydown} />

<div class="new-window" bind:this={root}>
  <button
    class="trigger"
    class:open
    title={error ?? "New window"}
    aria-label="New window"
    aria-haspopup="menu"
    aria-expanded={open}
    onclick={() => (open = !open)}
  >
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <rect x="1.5" y="2.5" width="10" height="9" rx="1.5" />
      <path d="M1.5 5h10" />
      <path d="M12.5 9.5v5M10 12h5" />
    </svg>
  </button>
  {#if open}
    <div class="menu" role="menu">
      <button role="menuitem" onclick={() => create("input")}>New Input Window</button>
      <button role="menuitem" onclick={() => create("output")}>New Output Window</button>
      <div class="separator" role="separator"></div>
      <button role="menuitem" onclick={showLicenses}>Third-Party Licenses</button>
    </div>
  {/if}
</div>

<style>
  /* Pinned to the left edge of the top strip, over its whole height (even
     when the strip wraps onto two rows), with a divider on its right. The
     button sits inside with a small margin all round. */
  .new-window {
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    width: var(--strip-menu-width);
    padding: 6px;
    border-right: 1px solid var(--border);
  }

  .trigger {
    width: 100%;
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0;
    border-radius: 6px;
    /* A step lighter than other buttons, to set it apart. */
    background: #2e3646;
    border-color: #3a4354;
    color: #c3ccda;
  }

  .trigger:hover,
  .trigger.open {
    background: #364052;
    color: var(--text);
  }

  .trigger.open {
    border-color: var(--accent);
  }

  svg {
    width: 18px;
    height: 18px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.4;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .menu {
    position: absolute;
    top: calc(100% - 2px);
    left: 6px;
    z-index: 10;
    display: flex;
    flex-direction: column;
    min-width: 170px;
    padding: 4px;
    background: var(--panel-2);
    border: 1px solid var(--border);
    border-radius: 6px;
    box-shadow: 0 6px 18px rgba(0, 0, 0, 0.45);
  }

  .menu button {
    height: 28px;
    padding: 0 10px;
    text-align: left;
    background: transparent;
    border-color: transparent;
    white-space: nowrap;
  }

  .separator {
    height: 1px;
    margin: 4px 6px;
    background: var(--border);
  }

  .menu button:hover,
  .menu button:focus-visible {
    background: var(--accent);
    border-color: var(--accent);
    color: #06121f;
  }
</style>
