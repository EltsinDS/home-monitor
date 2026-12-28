<script lang="ts">
  import { onMount, onDestroy, untrack } from "svelte";
  import { get, send, url } from "./api";
  import type { Preferences, Section, FileRoot, T, Management } from "./types";
  import Integrations from "./Integrations.svelte";
  let {
    preferences,
    t,
    save,
    management,
    loginLinks,
  }: {
    preferences: Preferences;
    t: T;
    save: (p: Preferences) => Promise<Preferences>;
    management: Management;
    loginLinks: boolean;
  } = $props();
  let draft = $state<Preferences>(
    untrack(() => JSON.parse(JSON.stringify(preferences))),
  );
  let roots = $state<FileRoot[]>([]),
    message = $state(""),
    busy = $state(false);
  let link = $state(""), linkMessage = $state(""), linkBusy = $state(false);
  let linkTimer: ReturnType<typeof setTimeout>;
  let alive = true;
  onDestroy(() => { alive = false; clearTimeout(linkTimer); });
  async function createLink() {
    linkBusy = true;
    linkMessage = "";
    try {
      const result = await send<{code: string; expires_in: number}>("api/auth/link", {});
      if (!alive) return;
      const target = url("./");
      target.hash = "login=" + result.code;
      link = target.toString();
      clearTimeout(linkTimer);
      linkTimer = setTimeout(() => { link = ""; linkMessage = ""; }, result.expires_in * 1000);
      await copyLink();
    } catch { linkMessage = t("operationFailed"); }
    finally { linkBusy = false; }
  }
  async function copyLink() {
    try { await navigator.clipboard.writeText(link); linkMessage = t("loginLinkCopied"); }
    catch { linkMessage = t("loginLinkManual"); }
  }
  const all: Section[] = [
    "overview",
    "hardware",
    "network",
    "devices",
    "containers",
    "services",
    "files",
    "terminal",
    "alerts",
    "backups",
    "settings",
  ];
  let ordered = $derived([
    ...draft.sections,
    ...all.filter((s) => !draft.sections.includes(s)),
  ]);
  onMount(() => {
    get<FileRoot[]>("api/files/roots")
      .then((r) => (roots = r))
      .catch(() => {});
  });
  const monitoring: Section[] = [
    "overview",
    "hardware",
    "network",
    "devices",
    "containers",
    "services",
  ];
  function mayHide(section: Section) {
    return (
      section !== "settings" &&
      (!monitoring.includes(section) ||
        draft.sections.filter((s) => monitoring.includes(s)).length > 1)
    );
  }
  function toggle(section: Section) {
    if (section === "settings") return;
    if (draft.sections.includes(section)) {
      if (!mayHide(section)) return;
      draft.sections = draft.sections.filter((s) => s !== section);
      if (draft.default_section === section)
        draft.default_section = draft.sections[0];
    } else draft.sections = [...draft.sections, section];
  }
  function move(section: Section, offset: number) {
    const i = draft.sections.indexOf(section);
    if (i < 0 || i + offset < 0 || i + offset >= draft.sections.length) return;
    const copy = [...draft.sections];
    [copy[i], copy[i + offset]] = [copy[i + offset], copy[i]];
    draft.sections = copy;
  }
  async function apply() {
    busy = true;
    message = "";
    try {
      draft = await save(JSON.parse(JSON.stringify(draft)));
      message = t("done");
    } catch (e) {
      message = e instanceof Error ? e.message : t("operationFailed");
    } finally {
      busy = false;
    }
  }
</script>

<div class="section-heading">
  <div>
    <h2>{t("settings")}</h2>
    <p>{t("settingsHelp")}</p>
  </div>
  <button class="primary-button" disabled={busy} onclick={apply}
    >{t("save")}</button
  >
</div>
{#if message}<p class="notice">{message}</p>{/if}
<div class="settings-grid">
  <div class="card">
    <h3>{t("visibleSections")}</h3>
    {#each ordered as section}<div class="simple-row">
        <label class="remember"
          ><input
            type="checkbox"
            checked={draft.sections.includes(section)}
            disabled={draft.sections.includes(section) && !mayHide(section)}
            onchange={() => toggle(section)}
          />{t(section)}</label
        >
        <div class="button-row">
          <button
            class="icon-button"
            disabled={draft.sections.indexOf(section) <= 0}
            aria-label={t("moveUp")}
            onclick={() => move(section, -1)}>↑</button
          ><button
            class="icon-button"
            disabled={!draft.sections.includes(section) ||
              draft.sections.indexOf(section) === draft.sections.length - 1}
            aria-label={t("moveDown")}
            onclick={() => move(section, 1)}>↓</button
          >
        </div>
      </div>{/each}
  </div>
  <div class="card">
    <h3>{t("defaultSection")}</h3>
    <select bind:value={draft.default_section}
      >{#each draft.sections as section}<option value={section}
          >{t(section)}</option
        >{/each}</select
    >
    <h3>{t("startFolder")}</h3>
    <select bind:value={draft.file_start_root}
      ><option value={null}>{t("home")}</option>{#each roots as root}<option
          value={root.id}>{root.label}</option
        >{/each}</select
    >
    <h3>{t("management")}</h3>
    {#each Object.entries(management) as [key, value]}<div class="simple-row">
        <span>{t(key)}</span><span
          class="badge {(Array.isArray(value) ? value.length : value)
            ? 'good'
            : ''}"
          >{Array.isArray(value)
            ? `${value.length} ${t("services")}`
            : t(value ? "available" : "disabled")}</span
        >
      </div>{/each}
  </div>
</div>
{#if loginLinks && window.isSecureContext}
  <div class="card">
    <h3>{t("loginLink")}</h3>
    <p class="muted">{t("loginLinkHelp")}</p>
    <button class="primary-button" disabled={linkBusy || !!link} onclick={createLink}>{t("createLoginLink")}</button>
    {#if link}<label>{t("loginLink")}<input readonly value={link} /></label><button class="quiet-button" onclick={copyLink}>{t("copyLoginLink")}</button>{/if}
    {#if linkMessage}<p class="muted">{linkMessage}</p>{/if}
  </div>
{/if}
{#if management.alerts}<Integrations {t} />{/if}
<h2 class="subheading">{t("aliases")}</h2>
<div class="card">
  {#each Object.entries(draft.aliases) as [id, label]}<div class="simple-row">
      <div><strong>{label}</strong><small>{id}</small></div>
      <button
        class="quiet-button"
        onclick={() => {
          delete draft.aliases[id];
        }}>{t("remove")}</button
      >
    </div>{:else}<p class="muted">{t("noAliases")}</p>{/each}
</div>
