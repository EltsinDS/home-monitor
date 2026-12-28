<script lang="ts">
  import RenameButton from "./Rename.svelte";
  import type { Snapshot, T, Rename } from "./types";
  let {
    data,
    t,
    alias,
    rename,
    editable,
  }: {
    data: Snapshot;
    t: T;
    alias: (id: string, fallback: string) => string;
    rename: Rename;
    editable: boolean;
  } = $props();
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
            ><RenameButton
              id={`container:${c.Names}`}
              label={alias(`container:${c.Names}`, c.Names)}
              {editable}
              {rename}
              {t}
            /></td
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
