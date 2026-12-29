<script lang="ts">
  import Card from "./Card.svelte";
  import Metrics from "./Metrics.svelte";
  import Chart from "./Chart.svelte";
  import RenameButton from "./Rename.svelte";
  import type { Snapshot, History, T, Rename } from "./types";
  import { qty, bytes, rate, fmt, colors, dash } from "./format";
  let {
    data,
    history,
    t,
    locale,
    alias,
    rename,
    editable,
  }: {
    data: Snapshot;
    history: History | null;
    t: T;
    locale: string;
    alias: (id: string, fallback: string) => string;
    rename: Rename;
    editable: boolean;
  } = $props();
  const st = (name: string) =>
    data.collectors?.[name]?.state === "disabled"
      ? t("disabled")
      : t("unavailable");
</script>

<div class="section-heading">
  <div>
    <h2>{t("hardware")}</h2>
    <p>{data.hostname} · {data.kernel}</p>
  </div>
</div>
<div class="grid hardware">
  <Card
    title={t("processor")}
    subtitle={data.cpu
      ? `${data.cpu.model} · ${data.cpu.threads} ${t("threads")}`
      : st("cpu")}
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
    />
    <div class="disk-footer">
      <span>{t("free")} <b>{bytes(data.memory?.available, locale)}</b></span
      ><span
        >Swap <b
          >{bytes(data.memory?.swap_used, locale)} / {bytes(
            data.memory?.swap_total,
            locale,
          )}</b
        ></span
      >
    </div>
    <Chart
      {locale}
      title={t("memory")}
      {history}
      {t}
      series={[
        { key: "memory.usage", unit: "%", label: "RAM", color: colors.green },
        {
          key: "memory.temperature",
          unit: "°C",
          label: t("temperature"),
          color: colors.amber,
        },
      ]}
      max={100}
    /></Card
  >
  {#each data.gpus as gpu (gpu.id)}<Card
      title={alias(`gpu:${gpu.id}`, gpu.model)}
      subtitle={gpu.driver || gpu.id}
      >{#snippet action()}<RenameButton
          id={`gpu:${gpu.id}`}
          label={alias(`gpu:${gpu.id}`, gpu.model)}
          {editable}
          {rename}
          {t}
        />{/snippet}<Metrics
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
    >{:else}<div class="card empty">
      {data.collectors?.gpu?.state === "disabled" ? t("disabled") : t("noGpu")}
    </div>{/each}
</div>
<h2 class="subheading">{t("storage")}</h2>
<div class="grid disks">
  {#each data.disks as d (d.id)}<Card
      title={alias(`disk:${d.id}`, d.model || d.id)}
      subtitle={[d.id, d.transport, bytes(d.size, locale)]
        .filter(Boolean)
        .join(" · ")}
      badge={d.smart?.passed === true
        ? "SMART OK"
        : d.smart?.passed === false
          ? "SMART ERROR"
          : "SMART —"}
      tone={d.smart?.passed === true
        ? "good"
        : d.smart?.passed === false
          ? "bad"
          : ""}
      >{#snippet action()}<RenameButton
          id={`disk:${d.id}`}
          label={alias(`disk:${d.id}`, d.model || d.id)}
          {editable}
          {rename}
          {t}
        />{/snippet}<Metrics
        items={[
          {
            label: t("activity"),
            value: qty(d.usage, "%", 1, locale),
            tone: "green",
          },
          {
            label: t("temperature"),
            value: qty(d.temperature, "°C", 1, locale),
            tone: "amber",
            note:
              d.smart?.wear != null ? `${t("diskWear")} ${d.smart.wear}%` : "",
          },
        ]}
      />{#each d.filesystems as f}<div class="storage-line">
          <div class="row-between">
            <strong>{f.mount}</strong><span
              >{bytes(f.available, locale)} {t("free")}</span
            >
          </div>
          <div class="bar"><span style:width={`${f.usage || 0}%`}></span></div>
          <p class="note">{bytes(f.used, locale)} / {bytes(f.total, locale)}</p>
        </div>{/each}
      <div class="disk-footer">
        <span>{t("read")} <b>{rate(d.read, locale)}</b></span><span
          >{t("write")} <b>{rate(d.write, locale)}</b></span
        >
      </div>
      <Chart
        {locale}
        title={alias(`disk:${d.id}`, d.model || d.id)}
        {history}
        {t}
        series={[
          {
            key: `disk.${d.id}.read`,
            label: t("read"),
            color: colors.blue,
            scale: 1 / 1024,
          },
          {
            key: `disk.${d.id}.write`,
            label: t("write"),
            color: colors.green,
            scale: 1 / 1024,
          },
        ]}
        unit="KiB/s"
      /></Card
    >{:else}<div class="card empty">{t("noDisk")}</div>{/each}
</div>
<h2 class="subheading">{t("fans")}</h2>
<div class="grid hardware">
  {#each data.fans as fan (fan.id)}<Card
      title={alias(`fan:${fan.id}`, fan.label)}
      subtitle={fan.sensor}
      badge={t(fan.state === "unconfirmed" ? "unknown" : fan.state)}
      tone={fan.state === "running"
        ? "good"
        : fan.state === "stopped"
          ? "warn"
          : ""}
      >{#snippet action()}<RenameButton
          id={`fan:${fan.id}`}
          label={alias(`fan:${fan.id}`, fan.label)}
          {editable}
          {rename}
          {t}
        />{/snippet}<Metrics
        items={[
          {
            label: t("rpm"),
            value: qty(fan.rpm, t("rpm"), 0, locale),
            tone: "blue",
            note: fan.pwm != null ? `PWM ${fmt(fan.pwm, 0, locale)}%` : "",
          },
        ]}
      /><Chart
        {locale}
        title={alias(`fan:${fan.id}`, fan.label)}
        {history}
        {t}
        series={[
          { key: `fan.${fan.id}.rpm`, label: t("rpm"), color: colors.blue },
        ]}
        unit={t("rpm")}
      /></Card
    >{:else}<div class="card empty">{t("noFans")}</div>{/each}
</div>
{#if data.motherboard?.length}<h2 class="subheading">{t("motherboard")}</h2>
  <div class="grid hardware">
    {#each data.motherboard.filter((s) => s.verified) as sensor (sensor.id)}<Card
        title={alias(`board:${sensor.id}`, sensor.label)}
        subtitle={sensor.sensor}
        >{#snippet action()}<RenameButton
            id={`board:${sensor.id}`}
            label={alias(`board:${sensor.id}`, sensor.label)}
            {editable}
            {rename}
            {t}
          />{/snippet}<Metrics
          items={[
            {
              label: t("temperature"),
              value: qty(sensor.value, sensor.unit, 1, locale),
              tone: "amber",
            },
          ]}
        /><Chart
          {locale}
          title={alias(`board:${sensor.id}`, sensor.label)}
          {history}
          {t}
          series={[
            {
              key: `board.${sensor.id}`,
              label: sensor.label,
              color: colors.amber,
            },
          ]}
          unit={sensor.unit}
        /></Card
      >{/each}
  </div>
  <details class="panel">
    <summary
      >{t("rawSensors")}
      <span class="muted"
        >{data.motherboard.filter((s) => !s.verified).length}</span
      ></summary
    >
    <p class="note">{t("rawSensorHelp")}</p>
    <div class="table-wrap">
      <table>
        <thead
          ><tr
            ><th>{t("name")}</th><th>{t("device")}</th><th>{t("value")}</th><th
              >{t("status")}</th
            ><th></th></tr
          ></thead
        ><tbody
          >{#each data.motherboard.filter((s) => !s.verified) as sensor (sensor.id)}<tr
              ><td>{alias(`board:${sensor.id}`, sensor.label)}</td><td
                >{sensor.sensor}</td
              ><td
                >{qty(
                  sensor.value,
                  sensor.unit,
                  sensor.kind === "voltage" ? 3 : 1,
                  locale,
                )}</td
              ><td>{sensor.alarm === true ? t("alarm") : t("unverified")}</td
              ><td
                ><RenameButton
                  id={`board:${sensor.id}`}
                  label={alias(`board:${sensor.id}`, sensor.label)}
                  {editable}
                  {rename}
                  {t}
                /></td
              ></tr
            >{/each}</tbody
        >
      </table>
    </div>
  </details>{/if}
{#if data.custom_metrics.length}<h2 class="subheading">{t("customMetrics")}</h2>
  <div class="grid hardware">
    {#each data.custom_metrics as m (m.id)}<Card
        title={alias(`custom:${m.id}`, m.label)}
        subtitle={m.id}
        badge={t(m.state === "ok" ? "available" : "unavailable")}
        tone={m.state === "ok" ? "good" : ""}
        >{#snippet action()}<RenameButton
            id={`custom:${m.id}`}
            label={alias(`custom:${m.id}`, m.label)}
            {editable}
            {rename}
            {t}
          />{/snippet}<Metrics
          items={[
            {
              label: t("value"),
              value: qty(m.value, m.unit, 1, locale),
              tone: "blue",
            },
          ]}
        /><Chart
          {locale}
          title={alias(`custom:${m.id}`, m.label)}
          {history}
          {t}
          series={[
            { key: `custom.${m.id}`, label: m.label, color: colors.blue },
          ]}
          max={m.chart_max}
          unit={m.unit}
        /></Card
      >{/each}
  </div>{/if}
