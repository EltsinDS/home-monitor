<script lang="ts">
  import { onMount } from "svelte";
  import { get, send, url } from "./api";
  import { bytes } from "./format";
  import type { Archive, BackupPreferences, BackupStatus, T } from "./types";
  let { t, locale }: { t: T; locale: string } = $props();
  const providers = {
    "google-drive": "Google Drive",
    s3: "S3",
    sftp: "SFTP",
    webdav: "WebDAV",
    dropbox: "Dropbox",
  };
  const labels = {
    verified: "cloudVerified",
    failed: "cloudFailed",
    pending: "cloudPending",
    stale: "stale",
    unavailable: "unavailable",
  };
  let status = $state<BackupStatus | null>(null),
    draft = $state<BackupPreferences | null>(null),
    busy = $state(false),
    message = $state("");
  async function load(initial = false) {
    try {
      status = await get<BackupStatus>("api/backups");
      if (initial || !draft)
        draft = JSON.parse(JSON.stringify(status.preferences));
    } catch (e) {
      message = t(e instanceof Error ? e.message : "backupFailed");
    }
  }
  onMount(() => {
    void load(true);
    const timer = setInterval(() => load(), 4000);
    return () => clearInterval(timer);
  });
  async function apply() {
    if (!draft) return;
    busy = true;
    try {
      draft = await send<BackupPreferences>(
        "api/backups",
        JSON.parse(JSON.stringify(draft)),
        "PUT",
      );
      message = t("done");
      await load();
    } catch (e) {
      message = t(e instanceof Error ? e.message : "backupFailed");
    } finally {
      busy = false;
    }
  }
  async function create(root: string) {
    busy = true;
    message = "";
    try {
      await send("api/backups/create", { root });
      await load();
    } catch (e) {
      message = t(e instanceof Error ? e.message : "backupFailed");
    } finally {
      busy = false;
    }
  }
  async function remove(archive: Archive) {
    if (!window.confirm(t("deleteBackupConfirm"))) return;
    busy = true;
    try {
      await send("api/backups/delete", {
        root: archive.root,
        name: archive.name,
      });
      await load();
    } catch (e) {
      message = t(e instanceof Error ? e.message : "backupFailed");
    } finally {
      busy = false;
    }
  }
  function toggle(root: string) {
    if (!draft) return;
    draft.roots = draft.roots.includes(root)
      ? draft.roots.filter((id) => id !== root)
      : [...draft.roots, root];
  }
</script>

<div class="section-heading">
  <div>
    <h2>{t("backups")}</h2>
    <p>{t("backupsHelp")}</p>
  </div>
  <button
    class="primary-button"
    disabled={busy || !draft || !draft.roots.length}
    onclick={apply}>{t("save")}</button
  >
</div>
{#if message}<p class="notice">{message}</p>{/if}
{#if status && draft}
  <div class="settings-grid">
    <div class="card">
      <h3>{t("backupStorage")}</h3>
      <div class="number">{bytes(status.used_bytes, locale)}</div>
      <p class="subtitle">
        {t("limit")}
        {bytes(status.max_total_bytes, locale)}
      </p>
      <div class="bar">
        <span
          style:width={Math.min(
            100,
            (status.used_bytes / status.max_total_bytes) * 100,
          ) + "%"}
        ></span>
      </div>
      <p class="note">
        {t("archiveLimit")}
        {bytes(status.max_archive_bytes, locale)}
      </p>
      {#if status.running}<span class="badge warn"
          >{t("backupRunning")} · {status.running}</span
        >{:else if status.last_result}<span class="badge"
          >{t(status.last_result)}</span
        >{/if}
    </div>
    <div class="card">
      <h3>{t("schedule")}</h3>
      <label class="remember"
        ><input type="checkbox" bind:checked={draft.enabled} />{t(
          "automaticBackups",
        )}</label
      ><label class="form-label"
        >{t("intervalHours")}<select bind:value={draft.interval_hours}
          >{#each [6, 12, 24, 48, 168] as hours}<option value={hours}
              >{hours} h</option
            >{/each}</select
        ></label
      ><label class="form-label"
        >{t("retainArchives")}<input
          type="number"
          min="1"
          max="30"
          bind:value={draft.retain}
        /></label
      >
    </div>
  </div>
  {#if status.replication?.length}
    <h2 class="subheading">{t("cloudCopies")}</h2>
    {#each status.replication as report (report.provider)}
      <section class="card replication">
        <div class="row-between">
          <h3>
            {report.provider === "yandex"
              ? t("yandexDisk")
              : providers[report.provider]}
          </h3>
          <span
            class={[
              "badge",
              {
                good: report.state === "verified",
                bad: report.state === "failed",
                warn: report.state === "stale" || report.state === "pending",
              },
            ]}>{t(labels[report.state])}</span
          >
        </div>
        {#if report.checked}
          <div class="report-data">
            <div>
              <small>{t("cloudCheck")}</small>{new Date(
                report.checked * 1000,
              ).toLocaleString(locale)}
            </div>
            <div>
              <small>{t("cloudSuccess")}</small>{report.success
                ? new Date(report.success * 1000).toLocaleString(locale)
                : "—"}
            </div>
            <div>
              <small>{t("cloudMatched")}</small>{report.verified} / {status
                .archives.length}
            </div>
            <div><small>{t("cloudMissing")}</small>{report.pending}</div>
          </div>
        {/if}
      </section>
    {/each}
  {/if}
  <h2 class="subheading">{t("backupRoots")}</h2>
  <div class="card">
    {#each status.roots as root}<div class="simple-row">
        <label class="remember"
          ><input
            type="checkbox"
            checked={draft.roots.includes(root.id)}
            onchange={() => toggle(root.id)}
          />{root.label}</label
        ><button
          class="quiet-button"
          disabled={busy || !!status.running}
          onclick={() => create(root.id)}>{t("backupNow")}</button
        >
      </div>{:else}<p class="muted">{t("unavailable")}</p>{/each}
  </div>
  <h2 class="subheading">{t("archives")}</h2>
  <div class="table-wrap">
    <table>
      <thead
        ><tr
          ><th>{t("name")}</th><th>{t("time")}</th><th>{t("size")}</th><th
            >{t("actions")}</th
          ></tr
        ></thead
      ><tbody
        >{#each status.archives as archive (archive.root + archive.name)}<tr
            ><td
              >{status.roots.find((r) => r.id === archive.root)?.label ||
                archive.root}<small>{archive.name}</small></td
            ><td>{new Date(archive.timestamp * 1000).toLocaleString(locale)}</td
            ><td>{bytes(archive.size, locale)}</td><td
              ><div class="button-row">
                <a
                  class="quiet-button"
                  href={url("api/backups/download", {
                    root: archive.root,
                    name: archive.name,
                  }).toString()}
                  download>{t("download")}</a
                ><button
                  class="quiet-button danger"
                  disabled={busy || !!status.running}
                  onclick={() => remove(archive)}>{t("remove")}</button
                >
              </div></td
            ></tr
          >{:else}<tr><td colspan="4" class="empty">{t("noArchives")}</td></tr
          >{/each}</tbody
      >
    </table>
  </div>
{:else}<div class="card empty">{t("connecting")}</div>{/if}

<style>
  .replication {
    margin-bottom: 12px;
    overflow-wrap: anywhere;
  }
  .replication h3 {
    margin: 0;
  }
  .report-data {
    margin-top: 16px;
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(185px, 100%), 1fr));
    gap: 16px;
    font-variant-numeric: tabular-nums;
  }
  small {
    display: block;
    color: var(--muted);
    margin-bottom: 5px;
  }
</style>
