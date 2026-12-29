<script lang="ts">
  import { untrack } from "svelte";
  import uPlot from "uplot";
  import type { ChartData } from "./chartData";
  import { appearance } from "./theme.svelte";

  let {
    data,
    peaks,
    max,
    locale,
    onzoom,
    onpoint,
  }: {
    data: ChartData;
    peaks: boolean;
    max: number | null;
    locale: string;
    onzoom: (from: number, to: number) => void;
    onpoint: (idx: number | null) => void;
  } = $props();
  let host: HTMLDivElement;
  let width = $state(0),
    height = $state(0);
  let plot: uPlot | undefined;
  let previous = "";
  $effect(() => {
    const observer = new ResizeObserver(([{ contentRect }]) => {
      width = Math.floor(contentRect.width);
      height = Math.floor(contentRect.height);
    });
    observer.observe(host);
    return () => {
      observer.disconnect();
      plot?.destroy();
    };
  });

  function render(
    d: ChartData,
    palette: string,
    peaks: boolean,
    max: number | null,
    locale: string,
    w: number,
    h: number,
  ) {
    if (w < 80 || h < 60) return;
    const css = getComputedStyle(host);
    const color = (key: string) => css.getPropertyValue("--" + key).trim();
    const lines: uPlot.Series[] = [{}];
    const bands: uPlot.Band[] = [];
    const aligned: uPlot.AlignedData = [d.times];
    const points = { show: false };
    const patterned =
      palette.startsWith("safe") || palette.startsWith("contrast");
    for (const [index, row] of d.rows.entries()) {
      const ink = color("series-" + index) || color(row.color);
      if (row.summary) {
        const first = lines.length;
        aligned.push(row.high, row.low);
        for (let i = 0; i < 2; i++)
          lines.push({
            stroke: "transparent",
            width: 0,
            points,
            spanGaps: false,
          });
        bands.push({ series: [first, first + 1], fill: ink + "50" });
      }
      aligned.push(peaks && row.summary ? row.high : row.mean);
      lines.push({
        label: row.label,
        stroke: ink,
        width: patterned ? 2.25 : 1.75,
        dash: patterned && index === 1 ? [7, 4] : [],
        spanGaps: false,
        points: {
          show: true,
          filter: (_u, idx) => {
            const a = _u.data[idx];
            const isolated = [];
            for (let i = 0; i < a.length; i++)
              if (a[i] != null && a[i - 1] == null && a[i + 1] == null)
                isolated.push(i);
            return isolated;
          },
          size: 4,
        },
      });
    }
    const key = JSON.stringify([
      palette,
      max,
      locale,
      d.step,
      d.end - d.start < 240,
      d.rows.map((r) => [r.key, r.color, r.label, !!r.summary]),
    ]);
    if (plot && key === previous) {
      if (plot.width !== w || plot.height !== h)
        plot.setSize({ width: w, height: h });
      plot.setData(aligned, false);
      plot.setScale("x", { min: d.start, max: d.end });
      plot.redraw();
      return;
    }
    plot?.destroy();
    previous = key;
    const time = new Intl.DateTimeFormat(locale, {
      hour: "2-digit",
      minute: "2-digit",
      hourCycle: "h23",
      second: d.end - d.start < 240 ? "2-digit" : undefined,
    });
    const stroke = color("muted"),
      grid = color("border");
    plot = new uPlot(
      {
        width: w,
        height: h,
        legend: { show: false },
        cursor: {
          drag: { x: true, y: false, setScale: false, dist: 8 },
          points: { show: false },
        },
        scales: {
          x: { time: true },
          y: {
            range: (_u, min, hi) => [
              Math.min(0, min),
              max == null ? Math.max(0.001, hi * 1.1) : Math.max(max, hi),
            ],
          },
        },
        axes: [
          {
            stroke,
            grid: { show: false },
            ticks: { stroke: grid },
            size: 29,
            space: 59,
            font: "11px system-ui",
            values: (_u, splits) => splits.map((v) => time.format(v * 1000)),
          },
          {
            stroke,
            grid: { stroke: grid },
            ticks: { stroke: grid },
            size: 45,
            font: "10px system-ui",
          },
        ],
        series: lines,
        bands,
        hooks: {
          setCursor: [
            (u) =>
              onpoint(
                u.cursor.left != null && u.cursor.left >= 0
                  ? (u.cursor.idx ?? null)
                  : null,
              ),
          ],
          setSelect: [
            (u) => {
              const { left, width } = u.select;
              if (width < 8) return;
              const from = Math.floor(u.posToVal(left, "x")),
                to = Math.ceil(u.posToVal(left + width, "x"));
              u.setSelect({ left: 0, top: 0, width: 0, height: 0 }, false);
              onzoom(from, to);
            },
          ],
        },
      },
      aligned,
      host,
    );
    plot.setScale("x", { min: d.start, max: d.end });
    const u = plot;
    u.over.addEventListener("pointermove", move);
    u.over.addEventListener("pointerdown", move);
    function move(e: PointerEvent) {
      if (e.pointerType === "mouse") return;
      const box = u.over.getBoundingClientRect();
      u.setCursor({ left: e.clientX - box.left, top: e.clientY - box.top });
    }
  }
  $effect(() => {
    const args = [
      data,
      appearance.palette,
      peaks,
      max,
      locale,
      width,
      height,
    ] as const;
    untrack(() => render(...args));
  });
</script>

<div class="chart-host" bind:this={host}></div>

<style>
  .chart-host {
    width: 100%;
    min-width: 0;
    height: var(--plot-height, 140px);
  }
  .chart-host :global(.u-over) {
    touch-action: pan-y;
    cursor: crosshair;
  }
  .chart-host :global(.u-select) {
    background: color-mix(in srgb, var(--blue) 22%, transparent);
  }
</style>
