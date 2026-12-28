<script lang="ts">
  import Card from "./Card.svelte";
  import RenameButton from "./Rename.svelte";
  import type { Snapshot, T, Rename, ManagementReply } from "./types";
  import { bytes, qty, dash } from "./format";
  import { send } from "./api";
  let {
    data,
    t,
    locale,
    alias,
    rename,
    editable,
    managed,
    refresh,
  }: {
    data: Snapshot;
    t: T;
    locale: string;
    alias: (id: string, fallback: string) => string;
    rename: Rename;
    editable: boolean;
    managed: boolean;
    refresh: () => void;
  } = $props();
  let busy = $state(false),
    message = $state("");
  async function manage(action: Record<string, unknown>, ask = false) {
    if (busy) return;
    if (ask && !window.confirm(t("confirmDevice"))) return;
    busy = true;
    message = "";
    try {
      await send<ManagementReply>("api/manage", action);
      message = t("done");
      refresh();
    } catch (e) {
      message = t(e instanceof Error ? e.message : "operationFailed");
    } finally {
      busy = false;
    }
  }
  const peerId = (p: { TailscaleIPs?: string[]; HostName?: string }) =>
    `tailscale:${p.TailscaleIPs?.[0] || p.HostName || "unknown"}`;
</script>

<div class="section-heading">
  <div>
    <h2>{t("devices")}</h2>
    <p>{t("connectedDevices")}</p>
  </div>
</div>
<div class="grid hardware">
  <Card
    title="Tailscale"
    badge={data.tailscale?.state === "Running"
      ? t("connected")
      : t("unavailable")}
    tone={data.tailscale?.state === "Running" ? "good" : ""}
    ><div class="number green">
      {data.tailscale?.peers.filter((p) => p.Online).length || 0}
      <small>/ {data.tailscale?.peers.length || 0}</small>
    </div>
    <p class="subtitle">{t("online")}</p></Card
  ><Card
    title="Bluetooth"
    badge={data.bluetooth?.state === "ok" ? t("available") : t("unavailable")}
    tone={data.bluetooth?.state === "ok" ? "good" : ""}
    ><div class="number blue">
      {data.bluetooth?.devices.filter((p) => p.connected).length || 0}
      <small>/ {data.bluetooth?.devices.length || 0}</small>
    </div>
    <p class="subtitle">{t("connected")} / {t("bluetoothKnown")}</p></Card
  >
</div>
<h2 class="subheading">{t("peers")}</h2>
<div class="table-wrap">
  <table>
    <thead
      ><tr
        ><th>{t("device")}</th><th>Tailscale IP</th><th>{t("status")}</th><th
          >{t("connection")}</th
        ><th>{t("traffic")}</th><th></th></tr
      ></thead
    ><tbody
      >{#each data.tailscale?.peers || [] as p}<tr
          ><td
            ><b>{alias(peerId(p), p.HostName || dash)}</b><small
              >{p.OS || ""}</small
            ></td
          ><td>{p.TailscaleIPs?.[0] || dash}</td><td
            class={p.Online ? "good-text" : ""}
            >{p.Online
              ? `${t("online")}${p.Active ? ` · ${t("active")}` : ""}`
              : t("offline")}</td
          ><td
            >{p.Active
              ? p.Direct
                ? t("direct")
                : p.Relay
                  ? `DERP ${p.Relay}`
                  : dash
              : dash}</td
          ><td>{bytes(p.RxBytes, locale)} / {bytes(p.TxBytes, locale)}</td><td
            ><RenameButton
              id={peerId(p)}
              label={alias(peerId(p), p.HostName || dash)}
              {editable}
              {rename}
              {t}
            /></td
          ></tr
        >{:else}<tr
          ><td colspan="6" class="empty"
            >{data.tailscale ? t("noPeers") : t("tailscaleMissing")}</td
          ></tr
        >{/each}</tbody
    >
  </table>
</div>
<h2 class="subheading">Bluetooth</h2>
<div class="grid hardware">
  {#each data.bluetooth?.adapters || [] as a (a.id)}<Card
      title={alias(`bt-adapter:${a.id}`, a.name || a.id)}
      subtitle={`${a.id} · ${a.address || dash}`}
      badge={a.powered === true
        ? t("on")
        : a.powered === false
          ? t("off")
          : t("unavailable")}
      tone={a.powered ? "good" : ""}
      >{#snippet action()}<RenameButton
          id={`bt-adapter:${a.id}`}
          label={alias(`bt-adapter:${a.id}`, a.name || a.id)}
          {editable}
          {rename}
          {t}
        />{/snippet}
      <div class="disk-footer">
        <span
          >{t("discoverable")}
          <b
            >{a.discoverable == null
              ? dash
              : a.discoverable
                ? t("yes")
                : t("no")}</b
          ></span
        ><span
          >{t("pairable")}
          <b>{a.pairable == null ? dash : a.pairable ? t("yes") : t("no")}</b
          ></span
        >
      </div>
      {#if managed}<div class="button-row">
          <button
            class="quiet-button"
            disabled={busy || a.powered === true}
            onclick={() =>
              manage({
                action: "bluetooth_power",
                adapter: a.id,
                enabled: true,
              })}>{t("on")}</button
          ><button
            class="quiet-button danger"
            disabled={busy || a.powered === false}
            onclick={() =>
              manage(
                { action: "bluetooth_power", adapter: a.id, enabled: false },
                true,
              )}>{t("off")}</button
          ><button
            class="primary-button"
            disabled={busy || a.powered !== true}
            onclick={() => manage({ action: "bluetooth_scan", adapter: a.id })}
            >{busy ? t("scanning") : t("scan")}</button
          >
        </div>{/if}</Card
    >{:else}<div class="card empty">{t("noBluetooth")}</div>{/each}
</div>
{#if message}<p class="notice">{message}</p>{/if}
<h2 class="subheading">{t("bluetoothKnown")}</h2>
<div class="table-wrap">
  <table>
    <thead
      ><tr
        ><th>{t("device")}</th><th>MAC</th><th>{t("status")}</th><th
          >{t("paired")}</th
        ><th>{t("battery")}</th><th>{t("actions")}</th></tr
      ></thead
    ><tbody
      >{#each data.bluetooth?.devices || [] as d (d.address)}<tr
          ><td
            >{alias(`bluetooth:${d.address}`, d.name || d.address)}<small
              >{d.adapter || ""}</small
            ></td
          ><td>{d.address}</td><td
            >{d.connected ? t("connected") : t("disconnected")}</td
          ><td>{d.paired ? t("yes") : t("no")}</td><td
            >{qty(d.battery, "%", 0, locale)}</td
          ><td
            ><div class="button-row">
              <RenameButton
                id={`bluetooth:${d.address}`}
                label={alias(`bluetooth:${d.address}`, d.name || d.address)}
                {editable}
                {rename}
                {t}
              />{#if managed && d.adapter}<button
                  class="quiet-button"
                  disabled={busy}
                  onclick={() =>
                    manage(
                      {
                        action: d.connected
                          ? "bluetooth_disconnect"
                          : d.paired
                            ? "bluetooth_connect"
                            : "bluetooth_pair",
                        adapter: d.adapter,
                        address: d.address,
                      },
                      true,
                    )}
                  >{d.connected
                    ? t("disconnect")
                    : d.paired
                      ? t("connect")
                      : t("pair")}</button
                >{/if}
            </div></td
          ></tr
        >{:else}<tr
          ><td colspan="6" class="empty">{t("noBluetoothDevices")}</td></tr
        >{/each}</tbody
    >
  </table>
</div>
