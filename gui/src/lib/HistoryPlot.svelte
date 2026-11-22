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
  // Either one graph holds every address, or each address gets its own graph,
  // stacked and scrolled vertically once they reach their minimum height.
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
    /** One graph per address instead of a single shared one. */
    split?: boolean;
  }

  let { addresses, span, paused = false, split = false }: Props = $props();

  const MAX_POINTS = 40000;
  /** Smallest height of one graph of the split view. */
  const MIN_SPLIT_HEIGHT = 110;
  /** Width of the legend column left of each split graph (see the CSS). */
  const SPLIT_LEGEND_WIDTH = 84;
  /** Vertical room between two graphs of the split view (see the CSS). */
  const SPLIT_GAP = 13;
  const Y_SPLITS = [0, 32, 64, 96, 128, 160, 192, 224, 255];

  let box: HTMLDivElement;
  let plots: uPlot[] = [];
  // Hovering one graph of the split view shows the same instant on all of them.
  const syncKey = `history-${Math.random().toString(36).slice(2)}`;

  // Raw samples, kept outside of Svelte's reactivity for speed.
  let times: number[] = [];
  let series: number[][] = [];
  // Session clock: `clock` seconds corresponded to performance.now() === `clockAt`.
  let clock = 0;
  let clockAt = 0;
  // Time at the right edge of the last drawing, reused while paused.
  let drawnAt = 0;
  // Set when the graphs must be redrawn even though they are paused.
  let dirty = false;

  /** Forgets everything; call when the watch list or the source changes. */
  export function reset() {
    times = [];
    series = addresses.map(() => []);
    dirty = true;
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

  function destroyPlots() {
    for (const p of plots) p.destroy();
    plots = [];
  }

  /** Series options of one watched address. */
  function line(index: number): uPlot.Series {
    return {
      label: `${addresses[index]}`,
      stroke: seriesColor(index),
      width: 1.5,
      points: { show: false },
      paths: uPlot.paths.stepped!({ align: 1 }),
    };
  }

  function build() {
    destroyPlots();
    if (!box || box.clientWidth < 50 || box.clientHeight < 80) return;
    const axis = {
      stroke: "#8b95a7",
      grid: { stroke: "#262c38", width: 1 },
      ticks: { stroke: "#262c38", width: 1 },
    };
    const make = (indices: number[]) =>
      new uPlot(
        {
          width: box.clientWidth,
          height: 80, // set by fit()
          scales: { x: { time: false }, y: { range: [0, 255] } },
          axes: [
            {
              ...axis,
              ...(split ? { size: 32 } : {}),
              values: (_u, ticks) => ticks.map((t) => (t === 0 ? "now" : `${t} s`)),
            },
            {
              ...axis,
              // Same width everywhere, so that stacked graphs line up.
              size: 44,
              // Fewer levels on short graphs, where they would overlap.
              splits: (u) => (u.bbox.height / uPlot.pxRatio < 150 ? [0, 128, 255] : Y_SPLITS),
            },
          ],
          series: [
            { label: "Time", value: (_u, v) => (v == null ? "–" : `${v.toFixed(2)} s`) },
            ...indices.map(line),
          ],
          cursor: { drag: { x: false, y: false }, sync: { key: syncKey } },
        },
        [[], ...indices.map(() => [])],
        box,
      );
    plots = split ? addresses.map((_, i) => make([i])) : [make(addresses.map((_, i) => i))];
    fit();
    dirty = true;
  }

  /**
   * Sizes the graphs so that their legends stay fully visible. When the
   * legend of the combined graph does not fit on one line its font shrinks
   * by a quarter, and if it still does not fit it wraps onto more lines,
   * taking height from the plot. Split graphs share the available height
   * down to MIN_SPLIT_HEIGHT each; below that the box scrolls. Their legends
   * sit in a column on their left, so they take width rather than height.
   */
  function fit() {
    if (!plots.length) return;
    const legendHeight = (p: uPlot) => {
      const legend = p.root.querySelector<HTMLElement>(".u-legend");
      if (!legend) return 34;
      const rows = Array.from(legend.querySelectorAll<HTMLElement>("tr"));
      legend.classList.remove("compact");
      if (rows.length > 1 && rows[rows.length - 1].offsetTop > rows[0].offsetTop) legend.classList.add("compact");
      return legend.offsetHeight + 4;
    };
    if (!split) {
      const p = plots[0];
      p.setSize({ width: box.clientWidth, height: Math.max(80, box.clientHeight - legendHeight(p)) });
      return;
    }
    const n = plots.length;
    const each = Math.max(MIN_SPLIT_HEIGHT, Math.floor((box.clientHeight - SPLIT_GAP * (n - 1)) / n));
    // The width is read again once the heights are set, because a vertical
    // scrollbar may have appeared and narrowed the box.
    const plotWidth = () => Math.max(50, box.clientWidth - SPLIT_LEGEND_WIDTH);
    for (const p of plots) p.setSize({ width: plotWidth(), height: each });
    const width = plotWidth();
    if (plots[0].width !== width) for (const p of plots) p.setSize({ width, height: each });
  }

  function frame() {
    if (plots.length && (!paused || dirty)) {
      dirty = false;
      const now = paused ? drawnAt : clock + (performance.now() - clockAt) / 1000;
      drawnAt = now;
      // Drop what has scrolled out of view.
      let drop = 0;
      while (drop < times.length - 1 && times[drop + 1] < now - span) drop++;
      if (drop > 0) {
        times.splice(0, drop);
        for (const s of series) s.splice(0, drop);
      }
      const xs = times.map((t) => t - now);
      const hold = xs.length > 0;
      // Hold the last value up to "now": DMX levels persist between frames.
      if (hold) xs.push(0);
      const ys = (i: number) => {
        const y = series[i].slice();
        if (hold) y.push(y[y.length - 1]);
        return y;
      };
      if (split) {
        // Only the graphs scrolled into view are redrawn.
        const top = box.scrollTop;
        const bottom = top + box.clientHeight;
        plots.forEach((p, i) => {
          const y = p.root.offsetTop; // the box is the offset parent
          if (y + p.root.offsetHeight < top || y > bottom) return;
          p.setData([xs, ys(i)], false);
          p.setScale("x", { min: -span, max: 0 });
        });
      } else {
        plots[0].setData([xs, ...series.map((_, i) => ys(i))], false);
        plots[0].setScale("x", { min: -span, max: 0 });
      }
      // The plot scrolls under a resting cursor: re-read the values under it,
      // which uPlot otherwise only does when the mouse moves.
      for (const p of plots) {
        const { left, top } = p.cursor;
        if (left != null && top != null && left >= 0 && top >= 0) p.setCursor({ left, top });
      }
    }
    raf = requestAnimationFrame(frame);
  }
  let raf = 0;

  // Rebuild when the set of series or the layout changes; only a new set of
  // series discards the recorded samples.
  let builtFor: number[] | null = null;
  $effect(() => {
    split;
    if (addresses !== builtFor) {
      builtFor = addresses;
      reset();
    }
    build();
  });

  onMount(() => {
    const observer = new ResizeObserver(() => {
      if (plots.length && box.clientWidth > 50 && box.clientHeight > 80) {
        fit();
        dirty = true;
      } else {
        build();
      }
    });
    observer.observe(box);
    raf = requestAnimationFrame(frame);
    return () => {
      cancelAnimationFrame(raf);
      observer.disconnect();
      destroyPlots();
    };
  });
</script>

<div class="plot" class:split bind:this={box} onscroll={() => (dirty = true)}></div>

<style>
  .plot {
    flex: 1;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
    position: relative;
  }

  .plot.split {
    overflow-y: auto;
  }

  /* Separator between stacked graphs; SPLIT_GAP in the script matches it. */
  .plot :global(.uplot + .uplot) {
    margin-top: 6px;
    padding-top: 6px;
    border-top: 1px solid var(--border);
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

  /* Split view: the legend is a column on the left of each graph, "Time"
     on one line and the address below it, left-aligned, in a small font. SPLIT_LEGEND_WIDTH in the script matches its width. */
  .plot.split :global(.uplot) {
    display: flex;
    align-items: center;
  }

  .plot.split :global(.u-legend) {
    order: -1;
    flex: none;
    width: 84px;
    margin: 0;
    padding-right: 4px;
    font-size: 9px;
    text-align: left;
  }

  .plot.split :global(.u-legend tbody) {
    display: grid;
    grid-template-columns: 100%;
    justify-items: start;
    row-gap: 2px;
  }

  .plot.split :global(.u-legend tr) {
    justify-content: flex-start;
  }

  .plot.split :global(.u-legend tr:first-child .u-value) {
    min-width: 6.5ch;
  }

  /* The time row carries an invisible colour marker, which pushed "Time"
     right of the address's marker below it. */
  .plot.split :global(.u-legend tr:first-child .u-marker) {
    display: none;
  }

  /* A quarter smaller when the legend does not fit on one line. */
  .plot :global(.u-legend.compact) {
    font-size: 10.5px;
  }
</style>
