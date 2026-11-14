<script lang="ts">
  import { capture } from "./pointer";
  // Rotary dial for a value from 0 to 255. Drag up or down, scroll, or use
  // the arrow keys; hold Shift for finer drags and bigger key/scroll steps.
  interface Props {
    value: number;
    size?: number;
  }

  let { value = $bindable(0), size = 160 }: Props = $props();

  const SWEEP = 270;
  const START = -135;
  const R = 40;

  function point(angle: number, radius: number): [number, number] {
    const rad = ((angle - 90) * Math.PI) / 180;
    return [50 + radius * Math.cos(rad), 50 + radius * Math.sin(rad)];
  }

  function arc(from: number, to: number): string {
    const [x0, y0] = point(from, R);
    const [x1, y1] = point(to, R);
    return `M ${x0} ${y0} A ${R} ${R} 0 ${to - from > 180 ? 1 : 0} 1 ${x1} ${y1}`;
  }

  let angle = $derived(START + (value / 255) * SWEEP);
  let needle = $derived(point(angle, 26));

  function set(v: number) {
    value = Math.max(0, Math.min(255, Math.round(v)));
  }

  let drag: { y: number; value: number } | null = null;

  function pointerdown(e: PointerEvent) {
    capture(e.currentTarget as Element, e);
    drag = { y: e.clientY, value };
  }

  function pointermove(e: PointerEvent) {
    if (!drag) return;
    set(drag.value + (drag.y - e.clientY) * (e.shiftKey ? 0.25 : 1));
  }

  function wheel(e: WheelEvent) {
    e.preventDefault();
    set(value + (e.deltaY < 0 ? 1 : -1) * (e.shiftKey ? 10 : 1));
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
</script>

<svg
  viewBox="0 0 100 100"
  width={size}
  height={size}
  role="slider"
  tabindex="0"
  aria-label="Value"
  aria-valuemin="0"
  aria-valuemax="255"
  aria-valuenow={value}
  onpointerdown={pointerdown}
  onpointermove={pointermove}
  onpointerup={() => (drag = null)}
  onpointercancel={() => (drag = null)}
  onwheel={wheel}
  onkeydown={keydown}
>
  <path class="track" d={arc(START, START + SWEEP)} />
  {#if value > 0}
    <path class="level" d={arc(START, angle)} />
  {/if}
  <circle class="knob" cx="50" cy="50" r="31" />
  <line class="needle" x1="50" y1="50" x2={needle[0]} y2={needle[1]} />
  <text x="50" y="92">{value}</text>
</svg>

<style>
  svg {
    cursor: ns-resize;
    touch-action: none;
    border-radius: 50%;
  }

  svg:focus-visible {
    outline: 2px solid var(--accent);
  }

  path {
    fill: none;
    stroke-width: 6;
    stroke-linecap: round;
  }

  .track {
    stroke: var(--panel-2);
  }

  .level {
    stroke: var(--accent);
  }

  .knob {
    fill: var(--panel-2);
    stroke: var(--border);
  }

  .needle {
    stroke: var(--text);
    stroke-width: 3;
    stroke-linecap: round;
  }

  text {
    fill: var(--text);
    font-size: 11px;
    font-weight: 600;
    text-anchor: middle;
  }
</style>
