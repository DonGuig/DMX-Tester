<script lang="ts">
  import { capture } from "./pointer";
  // The 512-square universe view shared by input and output windows. Each
  // square shows its address and fills up as its value rises, the fill colour
  // going from light blue (low) to red (high).
  import { onMount } from "svelte";

  interface Props {
    values: ArrayLike<number>;
    /** Slots actually carried by the signal; the rest are drawn as absent. */
    slotCount?: number;
    dimmed?: boolean;
    highlighted?: ReadonlySet<number> | null;
    /** Outline colour of highlighted squares, by address (default yellow). */
    highlightColors?: ReadonlyMap<number, string> | null;
    /** Called with a 1-based address on click, and while dragging across squares. */
    onpick?: (address: number, drag: boolean) => void;
    /** Called when the button that started a pick is released. */
    onrelease?: () => void;
    onhover?: (address: number | null) => void;
  }

  let {
    values,
    slotCount = 512,
    dimmed = false,
    highlighted = null,
    highlightColors = null,
    onpick,
    onrelease,
    onhover,
  }: Props = $props();

  const COUNT = 512;
  const COLUMN_CHOICES = [8, 10, 16, 20, 24, 25, 32, 40, 48, 50, 56, 64];
  const LOW = [140, 205, 255];
  const HIGH = [255, 45, 45];
  const COLORS = Array.from({ length: 256 }, (_, v) => {
    const t = v / 255;
    const c = LOW.map((low, i) => Math.round(low + (HIGH[i] - low) * t));
    return `rgb(${c[0]},${c[1]},${c[2]})`;
  });

  let box: HTMLDivElement;
  let canvas: HTMLCanvasElement;
  let width = $state(0);
  let height = $state(0);

  let layout = $derived.by(() => {
    if (width < 50 || height < 50) return null;
    let best = { cols: 32, cell: 0 };
    for (const cols of COLUMN_CHOICES) {
      const rows = Math.ceil(COUNT / cols);
      const cell = Math.floor(Math.min(width / cols, height / rows));
      if (cell > best.cell) best = { cols, cell };
    }
    if (best.cell < 4) return null;
    return { ...best, ox: Math.floor((width - best.cols * best.cell) / 2) };
  });

  // What is currently painted, so that only changed squares are redrawn.
  const painted = new Int16Array(COUNT).fill(-1);
  let paintedKey = "";

  function drawCell(ctx: CanvasRenderingContext2D, i: number, v: number, l: NonNullable<typeof layout>) {
    const gap = l.cell >= 14 ? 2 : 1;
    const s = l.cell - gap;
    const x = l.ox + (i % l.cols) * l.cell;
    const y = Math.floor(i / l.cols) * l.cell;
    const present = i < slotCount;

    ctx.clearRect(x, y, l.cell, l.cell);
    ctx.fillStyle = present ? "#232a36" : "#171b22";
    ctx.fillRect(x, y, s, s);
    if (v > 0) {
      const h = Math.max(1, Math.round((s * v) / 255));
      ctx.fillStyle = COLORS[v];
      ctx.fillRect(x, y + s - h, s, h);
    }
    if (l.cell >= 16) {
      const size = Math.max(7, Math.min(11, Math.floor(l.cell * 0.3)));
      ctx.font = `${size}px system-ui, sans-serif`;
      ctx.textBaseline = "top";
      ctx.textAlign = "left";
      ctx.fillStyle = "rgba(0,0,0,0.55)";
      ctx.fillText(String(i + 1), x + 3, y + 3);
      ctx.fillStyle = present ? "#e3e8f0" : "#566072";
      ctx.fillText(String(i + 1), x + 2, y + 2);
      if (l.cell >= 24 && present) {
        ctx.font = `600 ${size + 1}px system-ui, sans-serif`;
        ctx.textBaseline = "bottom";
        ctx.textAlign = "center";
        ctx.fillStyle = "rgba(0,0,0,0.6)";
        ctx.fillText(String(v), x + s / 2 + 1, y + s - 2);
        ctx.fillStyle = "#ffffff";
        ctx.fillText(String(v), x + s / 2, y + s - 3);
      }
    }
    if (highlighted?.has(i + 1)) {
      ctx.strokeStyle = highlightColors?.get(i + 1) ?? "#ffd34d";
      ctx.lineWidth = 2;
      ctx.strokeRect(x + 1, y + 1, s - 2, s - 2);
    }
  }

  $effect(() => {
    const l = layout;
    if (!l || !canvas) return;
    const dpr = window.devicePixelRatio || 1;
    const key = `${width}x${height}@${dpr}/${slotCount}`;
    const marks = highlighted; // redraw everything when the selection changes
    const markColors = highlightColors;
    const full = key !== paintedKey || marks !== paintedMarks || markColors !== paintedColors;
    if (key !== paintedKey) {
      canvas.width = Math.round(width * dpr);
      canvas.height = Math.round(height * dpr);
    }
    const ctx = canvas.getContext("2d")!;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    if (full) ctx.clearRect(0, 0, width, height);
    for (let i = 0; i < COUNT; i++) {
      const v = Math.max(0, Math.min(255, values[i] ?? 0));
      if (full || painted[i] !== v) {
        drawCell(ctx, i, v, l);
        painted[i] = v;
      }
    }
    paintedKey = key;
    paintedMarks = marks;
    paintedColors = markColors;
  });
  let paintedMarks: ReadonlySet<number> | null = null;
  let paintedColors: ReadonlyMap<number, string> | null = null;

  function addressAt(e: PointerEvent): number | null {
    const l = layout;
    if (!l) return null;
    const rect = canvas.getBoundingClientRect();
    const col = Math.floor((e.clientX - rect.left - l.ox) / l.cell);
    const row = Math.floor((e.clientY - rect.top) / l.cell);
    if (col < 0 || col >= l.cols || row < 0) return null;
    const i = row * l.cols + col;
    return i < COUNT ? i + 1 : null;
  }

  let lastPicked: number | null = null;

  function pointerdown(e: PointerEvent) {
    if (e.button !== 0) return;
    const address = addressAt(e);
    if (address === null) return;
    capture(canvas, e);
    lastPicked = address;
    onpick?.(address, false);
  }

  function pointermove(e: PointerEvent) {
    const address = addressAt(e);
    onhover?.(address);
    if (e.buttons & 1 && lastPicked !== null && address !== null && address !== lastPicked) {
      lastPicked = address;
      onpick?.(address, true);
    }
  }

  function pointerup() {
    if (lastPicked === null) return;
    lastPicked = null;
    onrelease?.();
  }

  onMount(() => {
    const observer = new ResizeObserver(() => {
      width = Math.floor(box.clientWidth);
      height = Math.floor(box.clientHeight);
    });
    observer.observe(box);
    return () => observer.disconnect();
  });
</script>

<div class="box" bind:this={box}>
  <canvas
    bind:this={canvas}
    class:dimmed
    class:pickable={!!onpick}
    style:width="{width}px"
    style:height="{height}px"
    onpointerdown={pointerdown}
    onpointermove={pointermove}
    onpointerup={pointerup}
    onpointercancel={pointerup}
    onpointerleave={() => onhover?.(null)}
  ></canvas>
</div>

<style>
  .box {
    position: relative;
    flex: 1;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
  }

  canvas {
    position: absolute;
    inset: 0;
    display: block;
    touch-action: none;
  }

  canvas.dimmed {
    opacity: 0.4;
  }

  canvas.pickable {
    cursor: pointer;
  }
</style>
