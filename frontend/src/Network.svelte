<script lang="ts">
  import { onMount } from "svelte";
  import Card from "./Card.svelte";
  import Metrics from "./Metrics.svelte";
  import Chart from "./Chart.svelte";
  import RenameButton from "./Rename.svelte";
  import { send } from "./api";
  import type {
    Snapshot,
    History,
    T,
    Rename,
    Interface,
    WifiStatus,
    WifiNetwork,
    ManagementReply,
  } from "./types";
  import { bytes, speed, colors, dash } from "./format";
  let {
    data,
    history,
    t,
    locale,
    alias,
    rename,
    editable,
    managed,
  }: {
    data: Snapshot;
    history: History | null;
    t: T;
    locale: string;
    alias: (id: string, fallback: string) => string;
    rename: Rename;
    editable: boolean;
    managed: boolean;
  } = $props();
  let wifi = $state<WifiStatus | null>(null),
    networks = $state<WifiNetwork[]>([]),
    busy = $state(false),
    message = $state("");
  let primary = $derived(
    (data.network?.interfaces || []).filter(
      (i) =>
        ["wifi", "ethernet", "vpn"].includes(i.group || "") ||
        i.id === "tailscale0",
    ),
  );
  let virtual = $derived(
    (data.network?.interfaces || []).filter((i) => !primary.includes(i)),
  );
  function classify(i: Interface) {
    return i.group === "wifi"
      ? "Wi-Fi"
      : i.group === "ethernet"
        ? "Ethernet"
        : i.group === "vpn"
          ? "VPN"
          : i.group === "container"
            ? "Docker"
            : t("virtualNetwork");
  }
  async function manage(
    action: Record<string, unknown>,
    confirmAction = false,
  ) {
    if (busy) return;
    if (confirmAction && !window.confirm(t("confirmNetwork"))) return;
    busy = true;
    message = "";
    try {
      const r = await send<
        ManagementReply<WifiStatus | { networks: WifiNetwork[] }>
      >("api/manage", action);
      if ("profiles" in r.data) wifi = r.data;
      if ("networks" in r.data) networks = r.data.networks;
      message = t("done");
    } catch (e) {
      let text = e instanceof Error ? e.message : "unavailable";
      message = t(text === "409" ? "operationFailed" : text);
      if (text === "wired_fallback_required") message = t("wiredFallback");
    } finally {
      busy = false;
    }
  }
  async function refresh() {
    await manage({ action: "wifi_status" });
  }
  onMount(() => {
    if (managed) refresh();
  });
</script>

{#snippet networkCard(i: Interface)}<Card
    title={alias(`net:${i.id}`, i.id)}
    subtitle={`${classify(i)} · ${i.addresses.filter((a) => !a.includes(":")).join(", ") || dash}`}
    badge={i.state === "up" ||
    (i.id === "tailscale0" && data.tailscale?.state === "Running")
      ? t("connected")
      : i.state === "down"
        ? t("disconnected")
        : i.state || dash}
    tone={i.state === "up" ||
    (i.id === "tailscale0" && data.tailscale?.state === "Running")
      ? "good"
      : ""}
    >{#snippet action()}<RenameButton
        id={`net:${i.id}`}
        label={alias(`net:${i.id}`, i.id)}
        {editable}
        {rename}
        {t}
      />{/snippet}<Metrics
      items={[
        {
          label: t("received"),
          value: speed(i.rx, locale),
          tone: "blue",
          note: bytes(i.rx_bytes, locale),
        },
        {
          label: t("sent"),
          value: speed(i.tx, locale),
          tone: "green",
          note: bytes(i.tx_bytes, locale),
        },
      ]}
    /><Chart
      {locale}
      title={alias(`net:${i.id}`, i.id)}
      {history}
      {t}
      series={[
        {
          key: `net.${i.id}.rx`,
          label: t("received"),
          color: colors.blue,
          scale: 1e-6,
        },
        {
          key: `net.${i.id}.tx`,
          label: t("sent"),
          color: colors.green,
          scale: 1e-6,
        },
      ]}
      unit="Mbps"
    /></Card
  >{/snippet}
<div class="section-heading">
  <div>
    <h2>{t("network")}</h2>
    <p>
      {t("defaultRoute")} · {data.network?.default_route?.device || dash} · {data
        .network?.default_route?.gateway || dash}
    </p>
  </div>
</div>
<div class="grid hardware">
  {#each primary as i (i.id)}{@render networkCard(i)}{:else}<div
      class="card empty"
    >
      {t("noInterfaces")}
    </div>{/each}
</div>
{#if virtual.length}<details class="panel">
    <summary
      >{t("virtualNetwork")}
      <span class="muted">{virtual.length}</span></summary
    >
    <div class="grid hardware">
      {#each virtual as i (i.id)}{@render networkCard(i)}{/each}
    </div>
  </details>{/if}
{#if managed}<h2 class="subheading">{t("wifiManagement")}</h2>
  <div class="card">
    <div class="row-between">
      <div>
        <h3>{wifi?.interface || "Wi-Fi"}</h3>
        <p class="subtitle">
          {wifi?.status?.ssid || dash} · {wifi?.status?.wpa_state ||
            t("unavailable")}
        </p>
      </div>
      <button class="quiet-button" disabled={busy} onclick={refresh}
        >{t("refresh")}</button
      >
    </div>
    <div class="button-row">
      <button
        class="quiet-button"
        disabled={busy}
        onclick={() => manage({ action: "wifi_radio", enabled: true })}
        >{t("on")}</button
      ><button
        class="quiet-button danger"
        disabled={busy}
        onclick={() => manage({ action: "wifi_radio", enabled: false }, true)}
        >{t("off")}</button
      ><button
        class="quiet-button"
        disabled={busy}
        onclick={() => manage({ action: "wifi_reconnect" })}
        >{t("connect")}</button
      ><button
        class="quiet-button danger"
        disabled={busy}
        onclick={() => manage({ action: "wifi_disconnect" }, true)}
        >{t("disconnect")}</button
      ><button
        class="primary-button"
        disabled={busy}
        onclick={() => manage({ action: "wifi_scan" })}
        >{busy ? t("scanning") : t("scan")}</button
      >
    </div>
    <p class="note">{t("wiredFallback")}</p>
    {#if message}<p class="notice">
        {message}
      </p>{/if}{#if wifi?.profiles.length}<h3>{t("savedNetworks")}</h3>
      <div class="table-wrap">
        <table>
          <tbody
            >{#each wifi.profiles as p}<tr
                ><td>{p.ssid}</td><td
                  >{p.flags.includes("CURRENT") ? t("connected") : ""}</td
                ><td
                  ><button
                    class="quiet-button"
                    disabled={busy || p.flags.includes("CURRENT")}
                    onclick={() =>
                      manage(
                        { action: "wifi_connect", network_id: p.id },
                        true,
                      )}>{t("connect")}</button
                  ></td
                ></tr
              >{/each}</tbody
          >
        </table>
      </div>{/if}{#if networks.length}<h3>{t("availableNetworks")}</h3>
      <div class="table-wrap">
        <table>
          <thead
            ><tr
              ><th>SSID</th><th>BSSID</th><th>{t("signal")}</th><th
                >{t("security")}</th
              ></tr
            ></thead
          ><tbody
            >{#each networks as n}<tr
                ><td>{n.ssid}</td><td>{n.bssid}</td><td
                  >{n.signal ?? dash} dBm</td
                ><td>{n.security || dash}</td></tr
              >{/each}</tbody
          >
        </table>
      </div>{/if}
  </div>{/if}
