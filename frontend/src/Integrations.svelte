<script lang="ts">
  import { onMount } from "svelte";
  import { get, send } from "./api";
  import { saveAlertSettings } from "./alertApi";
  import type { AlertStatus, AlertSettings, T } from "./types";
  let { t }: { t: T } = $props();
  let settings = $state<AlertSettings | null>(null);
  let token = $state(""),
    webhookUrl = $state(""),
    busy = $state(false),
    message = $state("");
  let chats = $state<{ id: string; name: string }[]>([]);
  async function load() {
    try {
      settings = (await get<AlertStatus>("api/alerts")).settings;
    } catch (e) {
      message = t(e instanceof Error ? e.message : "operationFailed");
    }
  }
  onMount(() => {
    void load();
  });
  async function save(secrets?: { token?: string; url?: string }) {
    if (!settings) return false;
    const topic = settings.telegram.message_thread_id;
    if (topic != null && (!Number.isInteger(topic) || topic < 1 || topic > 2147483647 || !settings.telegram.chat_id)) {
      message = t("invalidAlertSettings");
      return false;
    }
    try {
      settings = await saveAlertSettings(
        JSON.parse(JSON.stringify(settings)),
        secrets || {
          token: token.trim() || undefined,
          url: webhookUrl.trim() || undefined,
        },
      );
      token = "";
      webhookUrl = "";
      message = t("done");
      return true;
    } catch (e) {
      message = t(e instanceof Error ? e.message : "operationFailed");
      return false;
    }
  }
  async function apply() {
    busy = true;
    await save();
    busy = false;
  }
  async function discover() {
    if (!settings) return;
    busy = true;
    message = "";
    chats = [];
    if (token.trim() && !(await save())) {
      busy = false;
      return;
    }
    try {
      chats = await send<{ id: string; name: string }[]>(
        "api/alerts/telegram/chats",
        {},
      );
      if (!chats.length) message = t("noTelegramChats");
    } catch (e) {
      message = t(e instanceof Error ? e.message : "deliveryFailed");
    } finally {
      busy = false;
    }
  }
  async function test() {
    busy = true;
    message = "";
    if (await save())
      try {
        const reply = await send<{ result: string }>("api/alerts/test", {});
        message = reply.result;
      } catch (e) {
        message = t(e instanceof Error ? e.message : "deliveryFailed");
      }
    busy = false;
  }
  async function clear(kind: "telegram" | "webhook") {
    if (!settings || !window.confirm(t("removeSecretConfirm"))) return;
    busy = true;
    if (kind === "telegram") {
      settings.telegram.enabled = false;
      token = "";
      await save({ token: "" });
    } else {
      settings.webhook.enabled = false;
      webhookUrl = "";
      await save({ url: "" });
    }
    busy = false;
  }
</script>

<div class="section-heading integration-heading">
  <div>
    <h2>{t("integrations")}</h2>
    <p>{t("integrationsHelp")}</p>
  </div>
</div>
{#if settings}
  <div class="settings-grid">
    <div class="card integration-card">
      <div class="row-between">
        <h3>Telegram</h3>
        <span class="badge {settings.telegram.token_configured ? 'good' : ''}"
          >{t(
            settings.telegram.token_configured ? "configured" : "notConfigured",
          )}</span
        >
      </div>
      <p class="note">{t("telegramHelp")}</p>
      <label class="form-label"
        >{t("botToken")}<input
          type="password"
          bind:value={token}
          autocomplete="off"
          placeholder={settings.telegram.token_configured
            ? t("secretStored")
            : t("botToken")}
        /></label
      >
      <div class="button-row">
        <button
          class="quiet-button"
          disabled={busy ||
            (!token.trim() && !settings.telegram.token_configured)}
          onclick={discover}>{t("findChats")}</button
        >{#if settings.telegram.token_configured}<button
            class="quiet-button danger"
            disabled={busy}
            onclick={() => clear("telegram")}>{t("clearSecret")}</button
          >{/if}
      </div>
      {#if chats.length}<label class="form-label"
          >{t("chat")}<select bind:value={settings.telegram.chat_id}
            onchange={() => { if (settings) settings.telegram.message_thread_id = null; }}
            ><option value="">{t("selectChat")}</option
            >{#each chats as chat}<option value={chat.id}
                >{chat.name} · {chat.id}</option
              >{/each}</select
          ></label
        >{/if}
      <label class="form-label"
        >{t("chatId")}<input
          bind:value={settings.telegram.chat_id}
          inputmode="numeric"
          oninput={() => { if (settings) settings.telegram.message_thread_id = null; }}
          placeholder="123456789"
        /></label
      >
      <label class="form-label"
        >{t("telegramTopic")}<input
          type="number"
          min="1"
          max="2147483647"
          step="1"
          inputmode="numeric"
          disabled={!settings.telegram.chat_id}
          bind:value={settings.telegram.message_thread_id}
          placeholder={t("telegramDefault")}
        /></label
      >
      <label class="remember"
        ><input
          type="checkbox"
          bind:checked={settings.telegram.enabled}
          disabled={!settings.telegram.chat_id ||
            (!settings.telegram.token_configured && !token.trim())}
        />{t("enableNotifications")}</label
      >
    </div>
    <div class="card integration-card">
      <div class="row-between">
        <h3>{t("webhook")}</h3>
        <span class="badge {settings.webhook.url_configured ? 'good' : ''}"
          >{t(
            settings.webhook.url_configured ? "configured" : "notConfigured",
          )}</span
        >
      </div>
      <p class="note">{t("webhookHelp")}</p>
      <label class="form-label"
        >{t("format")}<select bind:value={settings.webhook.format}
          ><option value="json">JSON</option><option value="discord"
            >Discord</option
          ><option value="slack">Slack</option><option value="ntfy">ntfy</option
          ></select
        ></label
      >
      <label class="form-label"
        >HTTPS URL<input
          type="password"
          bind:value={webhookUrl}
          autocomplete="off"
          placeholder={settings.webhook.url_configured
            ? t("secretStored")
            : "https://…"}
        /></label
      >
      {#if settings.webhook.url_configured}<button
          class="quiet-button danger"
          disabled={busy}
          onclick={() => clear("webhook")}>{t("clearSecret")}</button
        >{/if}
      <label class="remember"
        ><input
          type="checkbox"
          bind:checked={settings.webhook.enabled}
          disabled={!webhookUrl.trim() && !settings.webhook.url_configured}
        />{t("enableNotifications")}</label
      >
    </div>
  </div>
  <div class="button-row integration-actions">
    <button class="primary-button" disabled={busy} onclick={apply}
      >{t("saveIntegrations")}</button
    ><button
      class="quiet-button"
      disabled={busy ||
        (!settings.telegram.enabled && !settings.webhook.enabled)}
      onclick={test}>{t("sendTest")}</button
    >
  </div>
{/if}
{#if message}<p class="notice" role="status">{message}</p>{/if}
