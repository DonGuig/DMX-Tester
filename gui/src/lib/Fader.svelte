<script lang="ts">
  import { capture } from "./pointer";
  // Vertical fader, 0 to 255. Drawn by hand so it behaves the same in every
  // system webview.
  interface Props {
    value: number;
    label?: string;
  }

  let { value = $bindable(0), label = "Fader" }: Props = $props();

  let track: HTMLDivElement;
  let dragging = false;

  function set(v: number) {
    value = Math.max(0, Math.min(255, Math.round(v)));
  }

  function fromPointer(e: PointerEvent) {
    const rect = track.getBoundingClientRect();
    set((1 - (e.clientY - rect.top) / rect.height) * 255);
  }

  function pointerdown(e: PointerEvent) {
    capture(track, e);
    dragging = true;
    fromPointer(e);
  }

  function keydown(e: KeyboardEvent) {
    const step = e.shiftKey ? 10 : 1;
    if (e.key === "ArrowUp" || e.key === "ArrowRight") set(value + step);
    else if (e.key === "ArrowDown" || e.key === "ArrowLeft") set(value - step);
    else if (e.key === "Home") set(0);
    else if (e.key === "End") set(255);
    else return;
    e.preventDefault();
  }

  function wheel(e: WheelEvent) {
    e.preventDefault();
    set(value + (e.deltaY < 0 ? 1 : -1) * (e.shiftKey ? 10 : 1));
  }
</script>

<div
  class="track"
  bind:this={track}
  role="slider"
  tabindex="0"
  aria-label={label}
  aria-orientation="vertical"
  aria-valuemin="0"
  aria-valuemax="255"
  aria-valuenow={value}
  onpointerdown={pointerdown}
  onpointermove={(e) => dragging && fromPointer(e)}
  onpointerup={() => (dragging = false)}
  onpointercancel={() => (dragging = false)}
  onkeydown={keydown}
  onwheel={wheel}
>
  <div class="slot"></div>
  <div class="level" style:height="{(value / 255) * 100}%"></div>
  <div class="thumb" style:bottom="{(value / 255) * 100}%"></div>
</div>

<style>
  .track {
    position: relative;
    flex: 1;
    width: 44px;
    min-height: 80px;
    margin: 9px 0;
    cursor: ns-resize;
    touch-action: none;
    border-radius: 4px;
  }

  .track:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 8px;
  }

  .slot,
  .level {
    position: absolute;
    left: 50%;
    bottom: 0;
    width: 6px;
    margin-left: -3px;
    border-radius: 3px;
  }

  .slot {
    top: 0;
    background: var(--bg);
    border: 1px solid var(--border);
  }

  .level {
    background: var(--accent);
  }

  .thumb {
    position: absolute;
    left: 4px;
    right: 4px;
    height: 18px;
    margin-bottom: -9px;
    border-radius: 4px;
    background: #cfd6e1;
    border-top: 8px solid #f4f6f9;
    border-bottom: 8px solid #aab3c2;
    box-shadow: 0 2px 4px rgba(0, 0, 0, 0.5);
  }
</style>
