<script lang="ts">
  import { onMount } from "svelte";
  import uPlot from "uplot";
  import type { History, Series, T } from "./types";
  let {
    history,
    series,
    max = null,
    unit = "",
    t,
    height = 126,
  }: {
    history: History | null;
    series: Series[];
    max?: number | null;
    unit?: string;
    t: T;
    height?: number;
  } = $props();
  let holder: HTMLDivElement;
  let plot: uPlot | null = null;
  let width = $state(0);
  let lastConfig = "";
  let available = $derived(series.some((s) => history?.series[s.key]?.length));
  onMount(() => {
    const observer = new ResizeObserver(([entry]) => {
      width = Math.floor(entry.contentRect.width);
    });
    observer.observe(holder);
    return () => {
      observer.disconnect();
      plot?.destroy();
    };
  });
  function render() {
    if (!holder || width < 80 || !history || !available) {
      plot?.destroy();
      plot = null;
      lastConfig = "";
      return;
    }
    const times = [
      ...new Set(
        series.flatMap((s) =>
          (history?.series[s.key] || []).map(([time]) => time),
        ),
      ),
    ].sort((a, b) => a - b);
    const aligned: uPlot.AlignedData = [
      times,
      ...series.map((s) => {
        const values = new Map(history!.series[s.key] || []);
        return times.map((time) => {
          const v = values.get(time);
          return v === undefined ? null : v * (s.scale ?? 1);
        });
      }),
    ];
    const config = JSON.stringify([series, max, unit]);
    if (!plot || lastConfig !== config) {
      plot?.destroy();
      const opts: uPlot.Options = {
        width,
        height,
        legend: { show: true, live: true },
        cursor: { drag: { x: false, y: false } },
        scales: {
          x: { time: true, range: () => [history!.start, history!.end] },
          y: {
            range: (_u, mn, mx) => [
              Math.min(0, mn),
              max == null ? Math.max(0.001, mx * 1.12) : Math.max(max, mx),
            ],
          },
        },
        axes: [
          {
            stroke: "#8c99a7",
            grid: { show: false },
            ticks: { stroke: "#293544" },
            font: "11px system-ui",
            size: 32,
            values: (_u, splits) =>
              splits.map((v) =>
                new Date(v * 1000).toLocaleTimeString(
                  document.documentElement.lang,
                  { hour: "2-digit", minute: "2-digit", hour12: false },
                ),
              ),
          },
          {
            stroke: "#8c99a7",
            grid: { stroke: "#26323d" },
            ticks: { stroke: "#26323d" },
            font: "10px system-ui",
            size: 44,
          },
        ],
        series: [
          { label: t("time") },
          ...series.map((s) => ({
            label: s.label,
            stroke: s.color,
            width: 1.6,
            spanGaps: false,
            points: { show: false },
            value: (_u: uPlot, value: number | null) =>
              value == null
                ? "—"
                : `${Number(value.toPrecision(3))}${unit ? ` ${unit}` : ""}`,
          })),
        ],
      };
      plot = new uPlot(opts, aligned, holder);
      lastConfig = config;
    } else {
      plot.setSize({ width, height });
      plot.setData(aligned);
      plot.setScale("x", { min: history.start, max: history.end });
    }
  }
  $effect(() => {
    history;
    series;
    max;
    unit;
    width;
    available;
    render();
  });
</script>

<div class="chart-wrap" style:min-height="{height + 30}px">
  <div class="chart-host" bind:this={holder}></div>
  {#if !available}<div class="chart-placeholder">{t("noData")}</div>{/if}
</div>
