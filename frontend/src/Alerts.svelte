<script lang="ts">
  import { onMount } from "svelte";
  import { get } from "./api";
  import { saveAlertSettings } from "./alertApi";
  import type {
    AlertStatus,
    AlertSettings,
    Snapshot,
    T,
    Navigate,
  } from "./types";
  let {
    data,
    t,
    locale,
    navigate,
  }: { data: Snapshot | null; t: T; locale: string; navigate: Navigate } =
    $props();
  let status = $state<AlertStatus | null>(null),
    draft = $state<AlertSettings | null>(null),
    busy = $state(false),
    message = $state("");
  const defaults = [
    "cpu.usage",
    "cpu.temperature",
    "memory.usage",
    "memory.temperature",
    "gpu.*.temperature",
    "gpu.*.usage",
    "disk.*.temperature",
    "filesystem.*.usage",
    "fan.*.rpm",
    "services.failed",
    "service.*.failed",
    "collector.stale",
  ];
  let metrics = $derived(
    [
      ...new Set([
        ...defaults,
        ...Object.keys(data?.metrics || {}),
        ...(draft?.rules.map((r) => r.metric) || []),
      ]),
    ].sort(),
  );
  async function load(initial = false) {
    try {
      const result = await get<AlertStatus>("api/alerts");
      status = result;
      if (initial || !draft)
        draft = JSON.parse(JSON.stringify(result.settings));
    } catch (e) {
      message = t(e instanceof Error ? e.message : "operationFailed");
    }
  }
  onMount(() => {
    void load(true);
    const timer = setInterval(() => load(), 10000);
    return () => clearInterval(timer);
  });
  async function apply() {
    if (!draft) return;
    busy = true;
    message = "";
    try {
      draft = await saveAlertSettings(JSON.parse(JSON.stringify(draft)));
      message = t("done");
      await load();
    } catch (e) {
      message = t(e instanceof Error ? e.message : "operationFailed");
    } finally {
      busy = false;
    }
  }
  function add() {
    if (!draft || draft.rules.length >= 32) return;
    draft.rules = [
      ...draft.rules,
      {
        id: "rule-" + Date.now() + "-" + Math.random().toString(36).slice(2, 7),
        metric: "cpu.temperature",
        enabled: true,
        below: false,
        threshold: 85,
        duration_seconds: 60,
        hysteresis: 3,
      },
    ];
  }
  const when = (value: number) => new Date(value * 1000).toLocaleString(locale);
</script>

<div class="section-heading">
  <div>
    <h2>{t("alerts")}</h2>
    <p>{t("alertsHelp")}</p>
  </div>
  <div class="button-row">
    <button class="quiet-button" onclick={() => navigate("settings")}
      >{t("integrations")}</button
    ><button class="primary-button" disabled={busy || !draft} onclick={apply}
      >{t("save")}</button
    >
  </div>
</div>
{#if message}<p class="notice" role="status">{message}</p>{/if}
{#if draft && status}
  <div class="grid hardware">
    <div class="card">
      <h3>{t("activeAlerts")}</h3>
      <div class="number {status.active.length ? 'amber' : 'green'}">
        {status.active.length}
      </div>
      <p class="note">
        {status.settings.enabled ? t("available") : t("disabled")}
      </p>
    </div>
    <div class="card">
      <h3>{t("integrations")}</h3>
      <div class="simple-row">
        <span>Telegram</span><span
          class="badge {status.settings.telegram.enabled ? 'good' : ''}"
          >{t(status.settings.telegram.enabled ? "on" : "off")}</span
        >
      </div>
      <div class="simple-row">
        <span>{t("webhook")}</span><span
          class="badge {status.settings.webhook.enabled ? 'good' : ''}"
          >{t(status.settings.webhook.enabled ? "on" : "off")}</span
        >
      </div>
      {#if status.last_delivery}<p class="note">{status.last_delivery}</p>{/if}
    </div>
  </div>
  <div class="section-heading">
    <h2 class="subheading">{t("alertRules")}</h2>
    <button
      class="quiet-button"
      disabled={draft.rules.length >= 32}
      onclick={add}>{t("addRule")}</button
    >
  </div>
  <label class="remember"
    ><input type="checkbox" bind:checked={draft.enabled} />{t(
      "enableAlerts",
    )}</label
  >
  <div class="table-wrap alert-table">
    <table>
      <thead
        ><tr
          ><th>{t("status")}</th><th>{t("metric")}</th><th>{t("condition")}</th
          ><th>{t("threshold")}</th><th>{t("durationSeconds")}</th><th
            >{t("hysteresis")}</th
          ><th></th></tr
        ></thead
      ><tbody>
        {#each draft.rules as rule (rule.id)}<tr
            ><td
              ><input
                aria-label={t("enabled")}
                type="checkbox"
                bind:checked={rule.enabled}
              /></td
            ><td
              ><select aria-label={t("metric")} bind:value={rule.metric}
                >{#each metrics as metric}<option value={metric}
                    >{metric}</option
                  >{/each}</select
              ></td
            ><td
              ><select aria-label={t("condition")} bind:value={rule.below}
                ><option value={false}>≥</option><option value={true}>≤</option
                ></select
              ></td
            ><td
              ><input
                aria-label={t("threshold")}
                type="number"
                step="any"
                bind:value={rule.threshold}
              /></td
            ><td
              ><input
                aria-label={t("durationSeconds")}
                type="number"
                min="0"
                max="86400"
                bind:value={rule.duration_seconds}
              /></td
            ><td
              ><input
                aria-label={t("hysteresis")}
                type="number"
                min="0"
                step="any"
                bind:value={rule.hysteresis}
              /></td
            ><td
              ><button
                class="quiet-button danger"
                onclick={() =>
                  draft &&
                  (draft.rules = draft.rules.filter((r) => r.id !== rule.id))}
                >{t("remove")}</button
              ></td
            ></tr
          >{/each}
      </tbody>
    </table>
  </div>
  {#if status.active.length}<h2 class="subheading">{t("activeAlerts")}</h2>
    <div class="table-wrap">
      <table>
        <thead
          ><tr
            ><th>{t("metric")}</th><th>{t("value")}</th><th>{t("time")}</th></tr
          ></thead
        ><tbody
          >{#each status.active as alert}<tr
              ><td>{alert.metric}</td><td
                >{alert.value.toLocaleString(locale, {
                  maximumFractionDigits: 2,
                })}</td
              ><td>{when(alert.since)}</td></tr
            >{/each}</tbody
        >
      </table>
    </div>{/if}
  <h2 class="subheading">{t("recentEvents")}</h2>
  <div class="table-wrap">
    <table>
      <thead
        ><tr
          ><th>{t("time")}</th><th>{t("metric")}</th><th>{t("value")}</th><th
            >{t("status")}</th
          ></tr
        ></thead
      ><tbody
        >{#each status.events as event}<tr
            ><td>{when(event.timestamp)}</td><td>{event.metric}</td><td
              >{event.value.toLocaleString(locale, {
                maximumFractionDigits: 2,
              })}</td
            ><td
              ><span class="badge {event.active ? 'warn' : 'good'}"
                >{t(event.active ? "alarm" : "recovered")}</span
              ></td
            ></tr
          >{:else}<tr><td colspan="4" class="empty">{t("noEvents")}</td></tr
          >{/each}</tbody
      >
    </table>
  </div>
{:else}<div class="card empty">{t("connecting")}</div>{/if}
