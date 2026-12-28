<script lang="ts">
  import RenameButton from "./Rename.svelte";
  import { send } from "./api";
  import type { Snapshot, T, Rename } from "./types";
  let {
    data,
    t,
    alias,
    rename,
    editable,
    managed,
    refresh,
  }: {
    data: Snapshot;
    t: T;
    alias: (id: string, fallback: string) => string;
    rename: Rename;
    editable: boolean;
    managed: boolean;
    refresh: () => void;
  } = $props();
  let busy = $state("");
  let message = $state("");
  async function manage(
    id: string,
    name: string,
    operation: "start" | "stop" | "restart",
  ) {
    if (
      busy ||
      !window.confirm(t("confirmOperation") + " " + name + " · " + t(operation))
    )
      return;
    busy = id;
    message = "";
    try {
      await send("api/manage", { action: "docker", id, operation });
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
    <h2>{t("containers")}</h2>
    <p>
      Docker · {data.containers?.filter((c) => c.State === "running").length ||
        0}
      {t("running")} / {data.containers?.length || 0}
    </p>
  </div>
</div>
{#if message}<p class="notice">{message}</p>{/if}
<div class="table-wrap">
  <table>
    <thead
      ><tr
        ><th>{t("container")}</th><th>{t("status")}</th><th>CPU</th><th>RAM</th
        ><th>{t("ports")}</th><th></th></tr
      ></thead
    ><tbody
      >{#each data.containers || [] as c (c.ID)}<tr
          ><td
            ><b>{alias(`container:${c.Names}`, c.Names)}</b><small
              >{c.Image}</small
            ></td
          ><td class={c.State === "running" ? "good-text" : ""}
            >{c.State}<small>{c.Status}</small></td
          ><td>{c.CPUPerc || "—"}</td><td>{c.MemUsage || "—"}</td><td
            >{c.Ports || "—"}</td
          ><td
            ><div class="button-row">
              {#if managed}
                {#if c.protected}<span class="badge"
                    >{t("protectedResource")}</span
                  >
                {:else if c.State === "running"}<button
                    class="quiet-button"
                    disabled={!!busy}
                    onclick={() => manage(c.ID, c.Names, "restart")}
                    >{t("restart")}</button
                  ><button
                    class="quiet-button danger"
                    disabled={!!busy}
                    onclick={() => manage(c.ID, c.Names, "stop")}
                    >{t("stop")}</button
                  >
                {:else}<button
                    class="quiet-button"
                    disabled={!!busy}
                    onclick={() => manage(c.ID, c.Names, "start")}
                    >{t("start")}</button
                  >{/if}
              {/if}
              <RenameButton
                id={`container:${c.Names}`}
                label={alias(`container:${c.Names}`, c.Names)}
                {editable}
                {rename}
                {t}
              />
            </div></td
          ></tr
        >{:else}<tr
          ><td colspan="6" class="empty"
            >{data.containers ? t("noContainers") : t("dockerMissing")}</td
          ></tr
        >{/each}</tbody
    >
  </table>
</div>
<h2 class="subheading">{t("dockerNetworks")}</h2>
<div class="table-wrap">
  <table>
    <thead
      ><tr
        ><th>{t("name")}</th><th>ID</th><th>{t("driver")}</th><th
          >{t("scope")}</th
        ><th></th></tr
      ></thead
    ><tbody
      >{#each data.docker_networks || [] as n (n.ID)}<tr
          ><td>{alias(`docker-net:${n.Name}`, n.Name)}</td><td>{n.ID}</td><td
            >{n.Driver}</td
          ><td>{n.Scope}</td><td
            ><RenameButton
              id={`docker-net:${n.Name}`}
              label={alias(`docker-net:${n.Name}`, n.Name)}
              {editable}
              {rename}
              {t}
            /></td
          ></tr
        >{:else}<tr><td colspan="5" class="empty">{t("unavailable")}</td></tr
        >{/each}</tbody
    >
  </table>
</div>
