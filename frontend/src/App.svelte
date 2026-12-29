<script lang="ts">
  import { onMount } from "svelte";
  import ThemeSelect from "./ThemeSelect.svelte";
  import Overview from "./Overview.svelte";
  import Hardware from "./Hardware.svelte";
  import Network from "./Network.svelte";
  import Devices from "./Devices.svelte";
  import Containers from "./Containers.svelte";
  import Services from "./Services.svelte";
  import Alerts from "./Alerts.svelte";
  import Backups from "./Backups.svelte";
  import Files from "./Files.svelte";
  import SettingsPanel from "./Settings.svelte";
  import { get, send, ApiError } from "./api";
  import dictionary from "./locales.json";
  import type {
    Session,
    Snapshot,
    History,
    Settings,
    Preferences,
    Section,
  } from "./types";
  const locales = dictionary as Record<string, Record<string, string>>;
  const languages: Record<string, string> = {
    en: "English",
    ru: "Русский",
    de: "Deutsch",
    es: "Español",
    fr: "Français",
    pt: "Português",
    zh: "中文",
    ja: "日本語",
  };
  const initial = localStorage.getItem("hm-language") || "en";
  let locale = $state(locales[initial] ? initial : "en");
  let t = $derived.by(() => {
    const words = locales[locale];
    return (key: string) => words?.[key] || locales.en[key] || key;
  });
  let session = $state<Session | null>(null),
    data = $state<Snapshot | null>(null),
    history = $state.raw<History | null>(null),
    settings = $state<Settings | null>(null),
    active = $state<Section>("overview"),
    range = $state(15),
    remember = $state(true),
    token = $state(""),
    message = $state(""),
    loading = $state(false),
    terminalOpened = $state(false),
    signInRequested = $state(false);
  let TerminalComponent = $state<
    typeof import("./Terminal.svelte").default | null
  >(null);
  let terminalLoading = $state(false),
    terminalLoadFailed = $state(false);
  let renameDialog: HTMLDialogElement;
  let renameId = $state(""),
    renameLabel = $state("");
  let authenticated = $derived(
      session !== null && (!session.required || session.authenticated),
    ),
    editable = $derived(
      settings?.editable === true && session?.role === "owner",
    );
  const navIcons: Record<Section, string> = {
    overview: "⌂",
    hardware: "▥",
    network: "⇄",
    devices: "◉",
    containers: "◇",
    services: "⚙",
    files: "▰",
    terminal: "›_",
    alerts: "♢",
    backups: "▣",
    settings: "⚙",
  };
  let navigation = $derived(
    (
      settings?.preferences.sections ||
      ([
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
      ] as Section[])
    ).filter((s) =>
      s === "files"
        ? session?.files
        : s === "settings"
          ? editable
          : s === "alerts" || s === "backups"
            ? session?.role === "owner" && settings?.management[s]
            : s === "terminal"
              ? session?.role === "owner" && settings?.management.terminal
              : true,
    ),
  );
  function navigate(section: Section) {
    if (!navigation.includes(section)) return;
    if (active !== section) window.scrollTo(0, 0);
    active = section;
    if (section === "terminal") {
      terminalOpened = true;
      void loadTerminal();
    }
    historyReplace(section);
  }
  async function loadTerminal() {
    if (TerminalComponent || terminalLoading) return;
    terminalLoading = true;
    terminalLoadFailed = false;
    try {
      TerminalComponent = (await import("./Terminal.svelte")).default;
    } catch {
      terminalLoadFailed = true;
    } finally {
      terminalLoading = false;
    }
  }
  function historyReplace(section: Section) {
    window.history.replaceState(null, "", "#" + section);
  }
  function choose(section?: Section) {
    const requested = (window.location.hash.slice(1) ||
      section ||
      settings?.preferences.default_section ||
      "overview") as Section;
    const next = navigation.includes(requested)
      ? requested
      : navigation[0] || "overview";
    navigate(next);
  }
  function alias(id: string, fallback: string) {
    return settings?.preferences.aliases[id] || fallback;
  }
  function rename(id: string, label: string) {
    renameId = id;
    renameLabel = label;
    renameDialog.showModal();
  }
  async function save(prefs: Preferences) {
    const p = await send<Preferences>("api/settings", prefs, "PUT");
    if (settings) settings = { ...settings, preferences: p };
    if (!navigation.includes(active)) navigate(p.default_section);
    return p;
  }
  async function renameSave() {
    if (!settings) return;
    const prefs: Preferences = JSON.parse(JSON.stringify(settings.preferences));
    if (renameLabel.trim()) prefs.aliases[renameId] = renameLabel.trim();
    else delete prefs.aliases[renameId];
    try {
      await save(prefs);
      renameDialog.close();
    } catch (e) {
      message = e instanceof Error ? e.message : t("operationFailed");
      renameDialog.close();
    }
  }
  function expired(e: unknown) {
    if (e instanceof ApiError && e.status === 401) {
      void initialize();
    }
  }
  let snapshotRunning = false,
    historyRunning = false;
  let stale = $state(false);
  let historyFailed = $state(false);
  async function refresh() {
    if (!authenticated || snapshotRunning) return;
    snapshotRunning = true;
    try {
      data = await get<Snapshot>("api/snapshot");
      stale =
        Date.now() / 1000 - data.timestamp >
        Math.max(30, data.sampling_seconds * 3);
    } catch (e) {
      stale = true;
      expired(e);
    } finally {
      snapshotRunning = false;
    }
  }
  async function refreshHistory() {
    if (!authenticated || historyRunning) return;
    historyRunning = true;
    const requested = range;
    try {
      const value = await get<History>("api/history", {
        minutes: requested,
        detail: "true",
      });
      if (range === requested) {
        history = value;
        historyFailed = false;
      }
    } catch (e) {
      if (range === requested) historyFailed = true;
      expired(e);
    } finally {
      historyRunning = false;
      if (range !== requested) void refreshHistory();
    }
  }
  async function initialize() {
    try {
      session = await get<Session>("api/auth/session");
      if (authenticated) {
        settings = await get<Settings>("api/settings");
        choose();
        void refresh();
        void refreshHistory();
      } else {
        data = null;
        history = null;
        settings = null;
        terminalOpened = false;
      }
    } catch (e) {
      message = e instanceof Error ? e.message : t("sessionError");
    }
  }
  async function login() {
    loading = true;
    message = "";
    try {
      await send("api/auth/login", { token, remember });
      token = "";
      signInRequested = false;
      await initialize();
    } catch (e) {
      message = t("invalidKey");
    } finally {
      loading = false;
    }
  }
  async function logout() {
    await send("api/auth/logout", {});
    await initialize();
  }
  async function handleHash() {
    if (location.hash.startsWith("#login=")) {
      const code = location.hash.slice(7);
      historyReplace("overview");
      loading = true;
      try {
        await send("api/auth/redeem", { code });
        signInRequested = false;
        message = "";
      } catch {
        message = t("invalidLoginLink");
      } finally {
        loading = false;
      }
      await initialize();
    } else if (session === null) {
      await initialize();
    } else choose();
  }
  onMount(() => {
    void handleHash();
    const poll = setInterval(refresh, 5000),
      hist = setInterval(refreshHistory, 30000);
    const hash = () => void handleHash();
    window.addEventListener("hashchange", hash);
    return () => {
      clearInterval(poll);
      clearInterval(hist);
      window.removeEventListener("hashchange", hash);
    };
  });
  function setRange(n: number) {
    if (range !== n) history = null;
    historyFailed = false;
    range = n;
    void refreshHistory();
  }
  $effect(() => {
    document.documentElement.lang = locale;
    localStorage.setItem("hm-language", locale);
  });
</script>

{#if !authenticated || signInRequested}<div class="login-layout">
    <div class="login-brand">
      <span class="brand-icon">H</span>
      <h1>Home Monitor</h1>
    </div>
    <form
      class="card login-card"
      onsubmit={(e) => {
        e.preventDefault();
        void login();
      }}
    >
      <h2>{t("accessTitle")}</h2>
      <p class="muted">{t("accessHelp")}</p>
      <label for="key">{t("accessKey")}</label><input
        id="key"
        type="password"
        bind:value={token}
        autocomplete="current-password"
        required
      /><label class="remember"
        ><input type="checkbox" bind:checked={remember} />{t("remember")}</label
      ><button class="primary-button full" disabled={loading || !session}
        >{t("signIn")}</button
      >{#if signInRequested && !session?.required}
        <button
          type="button"
          class="quiet-button full"
          onclick={() => (signInRequested = false)}>{t("cancel")}</button
        >
      {/if}{#if message}<p class="notice">{message}</p>{/if}
    </form>
    <ThemeSelect {t} />
    <select class="language-select" bind:value={locale} aria-label="Language"
      >{#each Object.entries(languages) as [code, label]}<option value={code}
          >{label}</option
        >{/each}</select
    >
  </div>
{:else}
  <div class="app-shell">
    <aside class="sidebar">
      <div class="brand">
        <span class="brand-icon">H</span>
        <div>
          <strong>Home Monitor</strong><small>{data?.hostname || "Linux"}</small
          >
        </div>
      </div>
      <nav aria-label="Navigation">
        {#each navigation as section}<button
            class={active === section ? "active" : ""}
            aria-label={t(section)}
            onclick={() => navigate(section)}
            ><span aria-hidden="true" class="nav-icon">{navIcons[section]}</span
            ><span>{t(section)}</span></button
          >{/each}
      </nav>
      <div class="sidebar-footer">
        <span class="dot {data && !stale ? 'good' : stale ? 'bad' : ''}"
        ></span><span
          >{stale ? t("stale") : data ? t("healthy") : t("connecting")}</span
        ><small>v0.5.1</small>
      </div>
    </aside>
    <div class="workspace">
      <header class="app-header">
        <div class="header-title">
          <strong>{data?.hostname || "Home Monitor"}</strong><span class="muted"
            >{data?.kernel || "Linux"}</span
          >
        </div>
        <div class="header-tools">
          <span class="badge"
            >{session?.role ? t(session.role) : t("viewer")}</span
          ><ThemeSelect {t} /><select
            class="language-select"
            bind:value={locale}
            aria-label="Language"
            >{#each Object.entries(languages) as [code, label]}<option
                value={code}>{label}</option
              >{/each}</select
          >{#if session?.authenticated}<button
              class="quiet-button"
              onclick={logout}>{t("signOut")}</button
            >{:else if session?.keys_configured}
            <button
              class="quiet-button"
              onclick={() => (signInRequested = true)}>{t("signIn")}</button
            >
          {/if}
        </div>
      </header>
      <main>
        {#if message}<p class="notice">
            {message}
            <button class="quiet-button" onclick={() => (message = "")}
              >{t("close")}</button
            >
          </p>{/if}
        {#if ["overview", "hardware", "network"].includes(active)}<div
            class="range-header"
          >
            <span class="muted"
              >{data
                ? new Date(data.timestamp * 1000).toLocaleTimeString(locale)
                : t("connecting")}</span
            >
            <div class="ranges">
              {#each [15, 60, 360, 1440] as mins, i}<button
                  class={range === mins ? "selected" : ""}
                  onclick={() => setRange(mins)}
                  >{t(["m15", "h1", "h6", "h24"][i])}</button
                >{/each}
            </div>
          </div>
          {#if historyFailed}<p class="notice" role="alert">
              {t("historyError")}
              <button class="quiet-button" onclick={refreshHistory}
                >{t("refresh")}</button
              >
            </p>{/if}
        {/if}
        {#if data && active === "overview"}<Overview
            {data}
            {history}
            {t}
            {locale}
            {navigate}
            {alias}
          />
        {:else if data && active === "hardware"}<Hardware
            {data}
            {history}
            {t}
            {locale}
            {alias}
            {rename}
            {editable}
          />
        {:else if data && active === "network"}<Network
            {data}
            {history}
            {t}
            {locale}
            {alias}
            {rename}
            {editable}
            managed={session?.role === "owner" && !!settings?.management.wifi}
          />
        {:else if data && active === "devices"}<Devices
            {data}
            {t}
            {locale}
            {alias}
            {rename}
            {editable}
            managed={session?.role === "owner" &&
              !!settings?.management.bluetooth}
            {refresh}
          />
        {:else if data && active === "containers"}<Containers
            {data}
            {t}
            {alias}
            {rename}
            {editable}
            managed={session?.role === "owner" && !!settings?.management.docker}
            {refresh}
          />
        {:else if data && active === "services"}<Services
            {data}
            {t}
            {refresh}
            reboot={session?.role === "owner" &&
              !!settings?.management.reboot &&
              window.isSecureContext}
            allowed={session?.role === "owner"
              ? settings?.management.systemd || []
              : []}
          />
        {:else if active === "alerts" && session?.role === "owner"}<Alerts
            {data}
            {t}
            {locale}
            {navigate}
          />
        {:else if active === "backups" && session?.role === "owner"}<Backups
            {t}
            {locale}
          />
        {:else if settings && active === "files" && session?.files}<Files
            {t}
            {locale}
            preferences={settings.preferences}
          />
        {:else if settings && active === "settings" && editable}<SettingsPanel
            {t}
            preferences={settings.preferences}
            {save}
            management={settings.management}
            loginLinks={!!session?.login_links}
          />
        {:else if active !== "terminal"}<div class="card empty">
            {t("connecting")}
          </div>{/if}
        {#if terminalOpened && session?.role === "owner" && settings?.management.terminal}<div
            hidden={active !== "terminal"}
          >
            {#if TerminalComponent}<TerminalComponent {t} />
            {:else}
              <div class="section-heading"><h2>{t("terminal")}</h2></div>
              <div class="card empty">
                {terminalLoadFailed
                  ? t("terminalUnavailable")
                  : t("connecting")}
                {#if terminalLoadFailed}<button
                    class="quiet-button"
                    onclick={() => location.reload()}>{t("refresh")}</button
                  >{/if}
              </div>
            {/if}
          </div>{/if}
      </main>
    </div>
  </div>
{/if}
<dialog bind:this={renameDialog}>
  <form
    onsubmit={(e) => {
      e.preventDefault();
      void renameSave();
    }}
  >
    <div class="dialog-header">
      <h3>{t("rename")}</h3>
      <button
        class="quiet-button"
        type="button"
        onclick={() => renameDialog.close()}>{t("close")}</button
      >
    </div>
    <label
      >{t("newLabel")}<input
        bind:value={renameLabel}
        maxlength="160"
        placeholder={t("newLabel")}
      /></label
    >
    <div class="dialog-actions">
      <button
        class="quiet-button"
        type="button"
        onclick={() => {
          renameLabel = "";
          void renameSave();
        }}>{t("resetAlias")}</button
      ><button class="primary-button" type="submit">{t("save")}</button>
    </div>
  </form>
</dialog>
