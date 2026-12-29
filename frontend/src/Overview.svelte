<script lang="ts">
  import Card from "./Card.svelte";
  import Metrics from "./Metrics.svelte";
  import Chart from "./Chart.svelte";
  import type { Snapshot, History, T, Navigate } from "./types";
  import { qty, bytes, colors, dash } from "./format";
  let {
    data,
    history,
    t,
    locale,
    navigate,
    alias,
  }: {
    data: Snapshot;
    history: History | null;
    t: T;
    locale: string;
    navigate: Navigate;
    alias: (id: string, fallback: string) => string;
  } = $props();
  const stateLabel = (state: string) =>
    t(
      state === "ok"
        ? "available"
        : state === "partial"
          ? "partial"
          : state === "disabled"
            ? "disabled"
            : "unavailable",
    );
  const space = $derived(
    data.disks
      .flatMap((d) => d.filesystems || [])
      .filter((f) => f.mount === "/" || f.mount === "/srv"),
  );
  const connected = $derived(
    (data.tailscale?.peers || []).filter((p) => p.Online).length +
      (data.bluetooth?.devices || []).filter((p) => p.connected).length,
  );
</script>

<div class="section-heading">
  <div>
    <h2>{t("overview")}</h2>
    <p>{data.hostname} · {data.kernel}</p>
  </div>
  <button class="quiet-button" onclick={() => navigate("hardware")}
    >{t("hardware")} →</button
  >
</div>
<div class="grid hardware overview-grid">
  <Card title={t("processor")} subtitle={data.cpu?.model || "CPU"}
    ><Metrics
      items={[
        {
          label: t("usage"),
          value: qty(data.cpu?.usage, "%", 1, locale),
          tone: "green",
        },
        {
          label: t("temperature"),
          value: qty(data.cpu?.temperature, "°C", 1, locale),
          tone: "amber",
          note: data.cpu?.temperature == null ? t("noSensor") : "",
        },
      ]}
    /><Chart
      {locale}
      title={t("processor")}
      {history}
      {t}
      series={[
        { key: "cpu.usage", unit: "%", label: "CPU", color: colors.green },
        {
          key: "cpu.temperature",
          unit: "°C",
          label: t("temperature"),
          color: colors.amber,
        },
      ]}
      max={100}
    /></Card
  >
  <Card
    title={t("memory")}
    subtitle={`${bytes(data.memory?.total, locale)} RAM`}
    ><Metrics
      items={[
        {
          label: t("used"),
          value: qty(data.memory?.usage, "%", 1, locale),
          tone: "green",
          note: bytes(data.memory?.used, locale),
        },
        {
          label: t("temperature"),
          value: qty(data.memory?.temperature, "°C", 1, locale),
          tone: "amber",
          note: data.memory?.temperature == null ? t("noSensor") : "",
        },
      ]}
    /><Chart
      {locale}
      title={t("memory")}
      {history}
      {t}
      series={[
        { key: "memory.usage", unit: "%", label: "RAM", color: colors.green },
      ]}
      max={100}
      unit="%"
    /></Card
  >
  {#each data.gpus as gpu (gpu.id)}
    <Card title={t("gpu")} subtitle={alias(`gpu:${gpu.id}`, gpu.model)}
      ><Metrics
        items={[
          {
            label: t("usage"),
            value: qty(gpu.usage, "%", 1, locale),
            tone: "green",
            note: gpu.usage == null ? t("noSensor") : "",
          },
          {
            label: t("temperature"),
            value: qty(gpu.temperature, "°C", 1, locale),
            tone: "amber",
            note: gpu.driver || "",
          },
        ]}
      /><Chart
        {locale}
        title={alias(`gpu:${gpu.id}`, gpu.model)}
        {history}
        {t}
        series={[
          {
            key: `gpu.${gpu.id}.usage`,
            unit: "%",
            label: "GPU",
            color: colors.green,
          },
          {
            key: `gpu.${gpu.id}.temperature`,
            unit: "°C",
            label: t("temperature"),
            color: colors.amber,
          },
        ]}
        max={100}
      /></Card
    >
  {/each}
  <Card
    title={t("storage")}
    subtitle={`${t("devices")} · ${data.disks.length}`}
  >
    {#each space as fs}<div class="storage-line">
        <div class="row-between">
          <strong>{fs.mount}</strong><span
            >{bytes(fs.available, locale)} {t("free")}</span
          >
        </div>
        <div class="bar"><span style:width={`${fs.usage || 0}%`}></span></div>
        <p class="note">{bytes(fs.used, locale)} / {bytes(fs.total, locale)}</p>
      </div>{/each}
    {#if !space.length}<p class="muted">{t("noDisk")}</p>{/if}
    <div class="disk-footer">
      {#each data.disks as d}<span
          >{alias(`disk:${d.id}`, d.id)}
          <strong>{qty(d.temperature, "°C", 0, locale)}</strong></span
        >{/each}
    </div>
  </Card>
  <Card title={t("fans")} subtitle={`${t("devices")} · ${data.fans.length}`}>
    {#each data.fans as f}<div class="simple-row">
        <span>{alias(`fan:${f.id}`, f.label)}</span><b class="blue"
          >{qty(f.rpm, t("rpm"), 0, locale)}</b
        >
      </div>{/each}{#if !data.fans.length}<p class="muted">
        {t("noFans")}
      </p>{/if}
  </Card>
  <Card title={t("devices")} subtitle={`${t("connected")} · ${connected}`}>
    <div class="simple-row">
      <span>Tailscale</span><b
        >{(data.tailscale?.peers || []).filter((p) => p.Online).length} / {data
          .tailscale?.peers.length || 0}</b
      >
    </div>
    <div class="simple-row">
      <span>Bluetooth</span><b
        >{(data.bluetooth?.devices || []).filter((d) => d.connected).length} / {data
          .bluetooth?.devices.length || 0}</b
      >
    </div>
    <button class="quiet-button full" onclick={() => navigate("devices")}
      >{t("devices")} →</button
    >
  </Card>
  <Card title={t("containers")} subtitle="Docker"
    ><div class="numbers">
      <div>
        <div class="number-label">{t("running")}</div>
        <div class="number green">
          {data.containers?.filter((c) => c.State === "running").length ?? dash}
        </div>
      </div>
      <div>
        <div class="number-label">{t("total")}</div>
        <div class="number">{data.containers?.length ?? dash}</div>
      </div>
    </div>
    <button class="quiet-button full" onclick={() => navigate("containers")}
      >{t("containers")} →</button
    ></Card
  >
</div>
<details class="panel status-panel">
  <summary
    >{t("collectorStatus")}
    <span class="muted"
      >{Object.values(data.collectors || {}).filter((c) => c.state === "ok")
        .length}/{Object.keys(data.collectors || {}).length}</span
    ></summary
  >
  <div class="status-list">
    {#each Object.entries(data.collectors || {}) as [id, c]}<span
        class="badge {c.state === 'ok'
          ? 'good'
          : c.state === 'partial'
            ? 'warn'
            : ''}">{t(id)} · {stateLabel(c.state)}</span
      >{/each}
  </div>
  <p class="note">
    {t("sampling")}
    {data.sampling_seconds}
    {t("seconds")} · {t("retention")}
    {data.history_days}
    {t("days")}
  </p>
</details>
