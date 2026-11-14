<script lang="ts">
  // Scrolling plot of the watched addresses over time. Samples are every
  // received frame, not screen refreshes, so short glitches stay visible.
  import { onMount } from "svelte";
  import uPlot from "uplot";
  import "uplot/dist/uPlot.min.css";
  import type { HistorySample } from "./ipc";

  interface Props {
    /** Watched addresses, in the order of the values of each sample. */
    addresses: number[];
    /** Seconds of history shown. */
    span: number;
    paused?: boolean;
  }

  let { addresses, span, paused = false }: Props = $props();

  const PALETTE = [
    "#4da3ff", "#ff6b6b", "#47d18c", "#ffc857", "#c792ea",
    "#5ad4e6", "#ff9f5a", "#a3e05c", "#ff7ac6", "#b0bac9",
  ];
  const MAX_POINTS = 40000;

  let box: HTMLDivElement;
  let plot: uPlot | null = null;

  // Raw samples, kept outside of Svelte's reactivity for speed.
  let times: number[] = [];
  let series: number[][] = [];
  // Session clock: `clock` seconds corresponded to performance.now() === `clockAt`.
  let clock = 0;
  let clockAt = 0;

  /** Forgets everything; call when the watch list or the source changes. */
  export function reset() {
    times = [];
    series = addresses.map(() => []);
  }

  /** Adds samples and re-synchronises the clock with the session's. */
  export function push(samples: HistorySample[], now: number) {
    clock = now;
    clockAt = performance.now();
    for (const sample of samples) {
      if (sample.v.length !== series.length) continue;
      times.push(sample.t);
      for (let i = 0; i < series.length; i++) series[i].push(sample.v[i]);
    }
    if (times.length > MAX_POINTS) {
      const extra = times.length - MAX_POINTS;
      times.splice(0, extra);
      for (const s of series) s.splice(0, extra);
    }
  }

  function build() {
    plot?.destroy();
    plot = null;
    if (!box || box.clientWidth < 50 || box.clientHeight < 80) return;
    const axis = {
      stroke: "#8b95a7",
      grid: { stroke: "#262c38", width: 1 },
      ticks: { stroke: "#262c38", width: 1 },
    };
    plot = new uPlot(
      {
        width: box.clientWidth,
        height: Math.max(80, box.clientHeight - 34),
        scales: { x: { time: false }, y: { range: [0, 255] } },
        axes: [
          { ...axis, values: (_u, ticks) => ticks.map((t) => (t === 0 ? "now" : `${t} s`)) },
          { ...axis, splits: () => [0, 32, 64, 96, 128, 160, 192, 224, 255] },
        ],
        series: [
          { label: "Time", value: (_u, v) => (v == null ? "–" : `${v.toFixed(2)} s`) },
          ...addresses.map((address, i) => ({
            label: `${address}`,
            stroke: PALETTE[i % PALETTE.length],
            width: 1.5,
            points: { show: false },
            paths: uPlot.paths.stepped!({ align: 1 }),
          })),
        ],
        cursor: { drag: { x: false, y: false } },
      },
      [[], ...addresses.map(() => [])],
      box,
    );
  }

  function frame() {
    if (plot && !paused) {
      const now = clock + (performance.now() - clockAt) / 1000;
      // Drop what has scrolled out of view.
      let drop = 0;
      while (drop < times.length - 1 && times[drop + 1] < now - span) drop++;
      if (drop > 0) {
        times.splice(0, drop);
        for (const s of series) s.splice(0, drop);
      }
      const xs = times.map((t) => t - now);
      const ys = series.map((s) => s.slice());
      // Hold the last value up to "now": DMX levels persist between frames.
      if (xs.length > 0) {
        xs.push(0);
        for (let i = 0; i < ys.length; i++) ys[i].push(ys[i][ys[i].length - 1]);
      }
      plot.setData([xs, ...ys], false);
      plot.setScale("x", { min: -span, max: 0 });
    }
    raf = requestAnimationFrame(frame);
  }
  let raf = 0;

  // Rebuild when the set of series changes.
  $effect(() => {
    addresses;
    reset();
    build();
  });

  onMount(() => {
    const observer = new ResizeObserver(() => {
      if (plot && box.clientWidth > 50 && box.clientHeight > 80) {
        plot.setSize({ width: box.clientWidth, height: Math.max(80, box.clientHeight - 34) });
      } else {
        build();
      }
    });
    observer.observe(box);
    raf = requestAnimationFrame(frame);
    return () => {
      cancelAnimationFrame(raf);
      observer.disconnect();
      plot?.destroy();
    };
  });
</script>

<div class="plot" bind:this={box}></div>

<style>
  .plot {
    flex: 1;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
  }
</style>
