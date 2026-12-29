<script lang="ts">
  import { chartFormatter } from "./format";
  import { tick } from "svelte";
  import { get } from "./api";
  import { chartData } from "./chartData";
  import ChartPlot from "./ChartPlot.svelte";
  import type { History, Series, T } from "./types";
  let {
    history,
    series,
    max = null,
    unit = "",
    t,
    locale,
    title,
  }: {
    history: History | null;
    series: Series[];
    max?: number | null;
    unit?: string;
    t: T;
    locale: string;
    title: string;
  } = $props();

  let peaks = $state(false),
    expanded = $state(false),
    loading = $state(false),
    failed = $state(false);
  let hover = $state<number | null>(null);
  let selection = $state.raw<History | null>(null);
  let dialog = $state<HTMLDialogElement>();
  let generation = 0;
  let current = $derived(selection ?? history);
  let chart = $derived(current ? chartData(current, series) : null);
  let index = $derived(hover ?? chart?.latest ?? 0);
  let detailed = $derived(chart?.rows.some((r) => r.summary));
  let baseDuration = $derived(history ? history.end - history.start : 0);
  let key = $derived(series.map((s) => s.key).join("/"));
  let display = $derived(chartFormatter(locale));
  let clock = $derived(
    new Intl.DateTimeFormat(locale, {
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
      hourCycle: "h23",
    }),
  );
  let date = $derived(
    new Intl.DateTimeFormat(locale, { day: "numeric", month: "short" }),
  );
  function at(time: number) {
    return clock.format(time * 1000);
  }
  function reset() {
    generation++;
    selection = null;
    hover = null;
    failed = false;
    loading = false;
  }
  $effect(() => {
    baseDuration;
    key;
    reset();
  });
  async function zoom(from: number, to: number) {
    if (!current || loading) return;
    from = Math.max(current.start, Math.floor(from));
    to = Math.min(current.end, Math.ceil(to));
    if (to - from < 10 || to - from >= current.end - current.start) return;
    const id = ++generation;
    failed = false;
    loading = true;
    try {
      const data = await get<History>("api/history", {
        from,
        to,
        detail: "true",
      });
      if (id === generation) {
        selection = data;
        hover = null;
      }
    } catch {
      if (id === generation) failed = true;
    } finally {
      if (id === generation) loading = false;
    }
  }
  function around(time: number) {
    if (!current) return;
    const span = Math.min(900, Math.floor((current.end - current.start) / 3));
    const start = Math.max(
      current.start,
      Math.min(time - span / 2, current.end - span),
    );
    void zoom(start, start + span);
  }
  async function expand() {
    hover = null;
    expanded = true;
    await tick();
    dialog?.showModal();
  }
</script>

{#snippet content()}
  <div class="chart-tools">
    {#if detailed}
      <div class="ranges">
        <button
          class={{ selected: !peaks }}
          aria-pressed={!peaks}
          onclick={() => (peaks = false)}>{t("chartMean")}</button
        >
        <button
          class={{ selected: peaks }}
          aria-pressed={peaks}
          onclick={() => (peaks = true)}>{t("chartPeaks")}</button
        >
      </div>
    {/if}
    {#if selection || failed || loading}
      <button class="chart-link" onclick={reset}>{t("chartReset")}</button>
    {/if}
    {#if !expanded}
      <button
        class="icon-button"
        title={t("chartExpand")}
        aria-label={t("chartExpand") + " · " + title}
        onclick={expand}
      >
        <svg
          width="16"
          height="16"
          viewBox="0 0 16 16"
          stroke="currentColor"
          fill="none"
          stroke-width="1.5"
          aria-hidden="true"
          ><path d="M2 6V2h4m4 0h4v4m0 4v4h-4m-4 0H2v-4" /></svg
        ></button
      >
    {/if}
  </div>
  {#if failed}<p class="notice" role="alert">{t("historyError")}</p>{/if}
  {#if chart && current}
    {#if expanded || selection}
      <p class="note">
        {date.format(current.start * 1000)}
        {at(current.start)} – {date.format(current.end * 1000)}
        {at(current.end)}
      </p>
    {/if}
    {#if chart.rows.some((r) => r.available)}
      <ChartPlot
        data={chart}
        {peaks}
        {max}
        {locale}
        onzoom={zoom}
        onpoint={(i) => (hover = i)}
      />
      <div class="chart-legend">
        {#if !peaks || !detailed}
          <time>{at(chart.times[index] ?? current.end)}</time>
        {/if}
        {#each chart.rows as row, seriesIndex}
          <span class="reading"
            ><span
              class="label"
              data-line={seriesIndex}
              style:--ink={`var(--series-${seriesIndex}, var(--${row.color}))`}
              >{row.label}</span
            >
            <strong
              >{display(
                (peaks && row.summary ? row.high[index] : row.mean[index]) ??
                  null,
                row.unit ?? unit,
              )}</strong
            >
            {#if peaks && row.peakTime[index] != null}<time
                >{at(row.peakTime[index])}</time
              >{/if}
          </span>
        {/each}
      </div>
      {#if detailed}
        <details open={expanded} class="chart-stats">
          <summary>{t("chartStats")}</summary>
          {#each chart.rows as row, seriesIndex}
            {#if row.summary}
              <div class="stat-row">
                <strong
                  class="label"
                  data-line={seriesIndex}
                  style:--ink={`var(--series-${seriesIndex}, var(--${row.color}))`}
                  >{row.label}</strong
                >
                <span
                  >{t("chartMin")}
                  <b>{display(row.summary.min, row.unit ?? unit)}</b></span
                >
                <span
                  >{t("chartMean")}
                  <b>{display(row.summary.average, row.unit ?? unit)}</b></span
                >
                <span
                  >{t("chartMax")}
                  <b>{display(row.summary.max, row.unit ?? unit)}</b></span
                >
                <button
                  class="chart-link"
                  disabled={loading || current.end - current.start < 30}
                  title={t("chartZoom")}
                  onclick={() => row.summary && around(row.summary.peak)}
                  >{date.format(row.summary.peak * 1000)} · {at(
                    row.summary.peak,
                  )} ⊕</button
                >
              </div>
            {/if}
          {/each}
          <p class="note">{t("chartHelp")}</p>
        </details>
      {/if}
    {:else}
      <p class="chart-placeholder">{t("noData")}</p>
    {/if}
  {/if}
{/snippet}

<div class="chart-wrap" aria-busy={loading}>
  {#if !current}
    <p class="chart-placeholder">{t("noData")}</p>
  {:else if expanded}
    <dialog
      bind:this={dialog}
      aria-label={title}
      onclose={() => {
        expanded = false;
        hover = null;
      }}
    >
      <div class="row-between">
        <h3>{title}</h3>
        <button class="quiet-button" onclick={() => dialog?.close()}
          >{t("close")}</button
        >
      </div>
      {@render content()}
    </dialog>
  {:else}
    {@render content()}
  {/if}
</div>

<style>
  .chart-wrap {
    min-width: 0;
    margin-top: 12px;
    overflow-wrap: anywhere;
    white-space: normal;
  }
  .chart-wrap[aria-busy="true"] {
    opacity: 0.68;
    cursor: progress;
  }
  dialog {
    width: 100vw;
    max-width: none;
    height: 100dvh;
    max-height: none;
    inset: 0;
    margin: 0;
    padding: clamp(14px, 3vw, 40px);
    border: 0;
    border-radius: 0;
    --plot-height: clamp(190px, 52dvh, 780px);
  }
  .chart-tools,
  .chart-legend,
  .stat-row,
  .reading {
    display: flex;
    align-items: center;
    gap: 6px 12px;
    flex-wrap: wrap;
    min-width: 0;
  }
  .chart-tools {
    margin-top: 8px;
    gap: 5px;
  }
  .chart-tools .ranges {
    margin: 0;
    flex-wrap: wrap;
    min-width: 0;
    max-width: 100%;
    padding: 2px;
  }
  .ranges button {
    padding: 5px 8px;
    white-space: normal;
    overflow-wrap: anywhere;
  }
  .icon-button {
    margin-left: auto;
    background: transparent;
    color: var(--muted);
  }
  .chart-legend,
  .chart-stats {
    color: var(--muted);
    font-size: 12px;
    line-height: 1.55;
  }
  .chart-legend {
    gap: 4px 14px;
    padding-block: 6px;
    min-height: 32px;
  }
  .reading {
    gap: 2px 6px;
  }
  .reading time {
    font-size: 11px;
  }
  .label {
    min-width: 0;
  }
  .label::before {
    content: "";
    display: inline-block;
    width: 8px;
    height: 8px;
    border-radius: 2px;
    background: var(--ink);
    margin-right: 5px;
  }
  :global(html:is([data-theme^="safe"], [data-theme^="contrast"]))
    .label::before {
    background: none;
    width: 20px;
    height: 0;
    border-radius: 0;
    border-top: 3px solid var(--ink);
    vertical-align: middle;
  }
  :global(html:is([data-theme^="safe"], [data-theme^="contrast"]))
    .label[data-line="1"]::before {
    border-top-style: dashed;
  }
  strong,
  b {
    font-weight: 600;
    color: var(--text);
    min-width: 0;
  }
  .chart-stats {
    border-top: 1px solid var(--border);
    margin-top: 4px;
  }
  summary {
    cursor: pointer;
    padding: 9px 0 0;
  }
  .stat-row {
    padding: 8px 0;
    gap: 4px 12px;
  }
  .stat-row strong {
    flex-basis: 100%;
  }
  .chart-link {
    border: 0;
    background: transparent;
    color: var(--blue);
    font-size: 12px;
    padding: 4px 0;
    white-space: normal;
    overflow-wrap: anywhere;
  }
  .chart-link:hover {
    text-decoration: underline;
  }
  .chart-placeholder {
    padding: 32px 0;
    text-align: center;
    color: var(--muted);
  }
</style>
