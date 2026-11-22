<script lang="ts" module>
  const PALETTE = [
    "#4da3ff", "#ff6b6b", "#47d18c", "#ffc857", "#c792ea",
    "#5ad4e6", "#ff9f5a", "#a3e05c", "#ff7ac6", "#b0bac9",
  ];

  /** Line colour of the `index`-th watched address. */
  export function seriesColor(index: number): string {
    return PALETTE[index % PALETTE.length];
  }
</script>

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
        height: Math.max(80, box.clientHeight - 34), // refined by fit()
        scales: { x: { time: false }, y: { range: [0, 255] } },
        axes: [
          { ...axis, values: (_u, ticks) => ticks.map((t) => (t === 0 ? "now" : `${t} s`)) },
          { ...axis, splits: () => [0, 32, 64, 96, 128, 160, 192, 224, 255] },
        ],
        series: [
          { label: "Time", value: (_u, v) => (v == null ? "–" : `${v.toFixed(2)} s`) },
          ...addresses.map((address, i) => ({
            label: `${address}`,
            stroke: seriesColor(i),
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
    fit();
  }

  /**
   * Sizes the plot so that the legend below it stays fully visible. When the
   * legend does not fit on one line its font shrinks by a quarter, and if it
   * still does not fit it wraps onto more lines, taking height from the plot.
   */
  function fit() {
    if (!plot) return;
    const width = box.clientWidth;
    const legend = plot.root.querySelector<HTMLElement>(".u-legend");
    const rows = legend ? Array.from(legend.querySelectorAll<HTMLElement>("tr")) : [];
    const wraps = () => rows.length > 1 && rows[rows.length - 1].offsetTop > rows[0].offsetTop;
    if (legend) {
      legend.classList.remove("compact");
      if (wraps()) legend.classList.add("compact");
    }
    const legendHeight = legend ? legend.offsetHeight + 4 : 34;
    plot.setSize({ width, height: Math.max(80, box.clientHeight - legendHeight) });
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
      // The plot scrolls under a resting cursor: re-read the values under it,
      // which uPlot otherwise only does when the mouse moves.
      const { left, top } = plot.cursor;
      if (left != null && top != null && left >= 0 && top >= 0) plot.setCursor({ left, top });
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
        fit();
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

  /* Legend: entries wrap onto extra lines instead of being cut off. */
  .plot :global(.uplot) {
    width: 100%;
  }

  .plot :global(.u-legend) {
    display: block;
    width: 100%;
  }

  .plot :global(.u-legend tbody) {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    column-gap: 8px;
  }

  /* Marker, "address:" and value centred on one shared line. uPlot centres
     the marker and label inside the header cell but leaves the value cell on
     the baseline, which made the values sit slightly higher. */
  .plot :global(.u-legend tr) {
    margin-right: 0;
    display: flex;
    align-items: center;
  }

  .plot :global(.u-legend th) {
    display: flex;
    align-items: center;
    padding-right: 1px;
  }

  /* Fixed-width values, so the layout does not shift as the cursor moves. */
  .plot :global(.u-legend .u-value) {
    min-width: 3ch;
    text-align: left;
    color: var(--muted);
    /* Same size and weight as the address label, which uPlot makes bold. */
    font-size: inherit;
    font-weight: 600;
    /* Browser default is 1px on each side of the cell: 25 % less space. */
    padding: 1px 1px 1px 0.5px;
    font-variant-numeric: tabular-nums;
  }

  .plot :global(.u-legend tr:first-child .u-value) {
    min-width: 7ch;
  }

  /* A quarter smaller when the legend does not fit on one line. */
  .plot :global(.u-legend.compact) {
    font-size: 10.5px;
  }
</style>
