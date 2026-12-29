<script lang="ts">
  import Reboot from "./Reboot.svelte";
  import { send } from "./api";
  import type { Snapshot, T } from "./types";
  let {
    data,
    t,
    allowed,
    reboot,
    refresh,
  }: {
    data: Snapshot;
    t: T;
    allowed: string[];
    reboot: boolean;
    refresh: () => void;
  } = $props();
  let search = $state(""),
    onlyManaged = $state(false),
    busy = $state(""),
    message = $state("");
  let list = $derived(
    (data.services || [])
      .filter(
        (s) =>
          (!onlyManaged || allowed.includes(s.unit)) &&
          (s.unit + " " + s.description)
            .toLowerCase()
            .includes(search.toLowerCase()),
      )
      .sort(
        (a, b) =>
          Number(allowed.includes(b.unit)) - Number(allowed.includes(a.unit)) ||
          a.unit.localeCompare(b.unit),
      ),
  );
  async function manage(unit: string, operation: "start" | "stop" | "restart") {
    if (
      busy ||
      !window.confirm(t("confirmOperation") + " " + unit + " · " + t(operation))
    )
      return;
    busy = unit;
    message = "";
    try {
      await send("api/manage", { action: "systemd", unit, operation });
      message = t("done");
      refresh();
    } catch (e) {
      message = t(e instanceof Error ? e.message : "operationFailed");
    } finally {
      busy = "";
    }
  }
</script>

<div class="section-heading">
  <div>
    <h2>{t("services")}</h2>
    <p>
      systemd · {data.services?.filter((s) => s.active === "active").length ||
        0}
      {t("running")} / {data.services?.length || 0}
    </p>
  </div>
  {#if reboot}<Reboot {t} host={data.hostname} />{/if}
</div>
<div class="row-between file-search">
  <input
    type="search"
    bind:value={search}
    placeholder={t("search")}
    aria-label={t("search")}
  /><label class="remember"
    ><input type="checkbox" bind:checked={onlyManaged} />{t(
      "managedOnly",
    )}</label
  >
</div>
{#if message}<p class="notice">{message}</p>{/if}
<div class="table-wrap">
  <table>
    <thead
      ><tr
        ><th>{t("service")}</th><th>{t("status")}</th><th>{t("actions")}</th
        ></tr
      ></thead
    ><tbody
      >{#each list as svc (svc.unit)}<tr
          ><td><strong>{svc.unit}</strong><small>{svc.description}</small></td
          ><td
            ><span
              class="badge {svc.active === 'active'
                ? 'good'
                : svc.active === 'failed'
                  ? 'bad'
                  : ''}">{svc.active}</span
            ><small>{svc.sub}</small></td
          ><td
            >{#if allowed.includes(svc.unit)}<div class="button-row">
                {#if svc.active === "active"}<button
                    class="quiet-button"
                    disabled={!!busy}
                    onclick={() => manage(svc.unit, "restart")}
                    >{t("restart")}</button
                  ><button
                    class="quiet-button danger"
                    disabled={!!busy}
                    onclick={() => manage(svc.unit, "stop")}>{t("stop")}</button
                  >{:else}<button
                    class="quiet-button"
                    disabled={!!busy}
                    onclick={() => manage(svc.unit, "start")}
                    >{t("start")}</button
                  >{/if}
              </div>{:else}<span class="muted">{t("readOnly")}</span>{/if}</td
          ></tr
        >{:else}<tr
          ><td colspan="3" class="empty"
            >{data.services ? t("noServices") : t("unavailable")}</td
          ></tr
        >{/each}</tbody
    >
  </table>
</div>
