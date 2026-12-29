<script lang="ts">
  import { onMount } from "svelte";
  import { send } from "./api";
  import type { T } from "./types";
  let { t, host }: { t: T; host: string } = $props();
  type Status = "idle" | "waiting" | "submitted" | "failed";
  type Reply = { data: { status: Status; seconds: number } };
  let status = $state<Status | null>(null);
  let seconds = $state(0),
    editing = $state(false),
    key = $state(""),
    busy = $state(false),
    error = $state("");
  let requestId = 0,
    checking = false;

  function close() {
    editing = false;
    key = "";
  }

  async function run(action: "reboot_status" | "reboot" | "reboot_cancel") {
    const poll = action === "reboot_status";
    if (busy || (poll && checking)) return;
    if (poll) checking = true;
    else {
      busy = true;
      error = "";
    }
    const id = ++requestId;
    try {
      const body = action === "reboot" ? { action, key } : { action };
      if (!poll) key = "";
      const { data } = await send<Reply>("api/manage", body);
      if (requestId !== id) return;
      status = data.status;
      seconds = data.seconds;
      if (status === "waiting" || status === "submitted") close();
      if (!poll || error === "unavailable" || status === "waiting") error = "";
    } catch (e) {
      if (id !== requestId) return;
      const code = e instanceof Error ? e.message : "";
      error = ["invalidKey", "busy", "disabled", "rebootNotPending"].includes(
        code,
      )
        ? code
        : "unavailable";
      if (error === "unavailable" && status !== "waiting") {
        status = null;
        close();
      }
    } finally {
      if (poll) checking = false;
      else busy = false;
    }
  }

  onMount(() => {
    void run("reboot_status");
    let ticks = 0;
    const interval = setInterval(() => {
      if (
        status === "waiting" ||
        status === "submitted" ||
        status === null ||
        ++ticks % 15 === 0
      )
        void run("reboot_status");
    }, 1000);
    return () => {
      ++requestId;
      clearInterval(interval);
    };
  });
</script>

<section class="reboot" aria-label={t("rebootServer")}>
  {#if status === "waiting"}
    <strong>{t("rebootIn")} {seconds} {t("seconds")} · {host}</strong>
    <button
      class="primary-button"
      disabled={busy || seconds < 1}
      onclick={() => run("reboot_cancel")}>{t("cancelReboot")}</button
    >
  {:else if status === "submitted"}
    <strong>{t("rebootSent")}</strong>
  {:else if status}
    {#if status === "failed"}<span class="danger">{t("operationFailed")}</span
      >{/if}
    {#if editing}
      <form
        onsubmit={(e) => {
          e.preventDefault();
          if (key && !busy) void run("reboot");
        }}
      >
        <strong>{t("rebootServer")} · {host}</strong>
        <p>{t("rebootWarning")}</p>
        <div class="button-row">
          <input
            type="password"
            required
            autocomplete="off"
            maxlength="256"
            placeholder={t("accessKey")}
            aria-label={t("accessKey")}
            disabled={busy}
            bind:value={key}
          />
          <button
            type="submit"
            class="quiet-button danger"
            disabled={busy || !key}>{t("scheduleReboot")}</button
          >
          <button
            type="button"
            class="quiet-button"
            disabled={busy}
            onclick={() => {
              close();
              error = "";
            }}>{t("cancel")}</button
          >
        </div>
      </form>
    {:else}
      <button class="quiet-button" onclick={() => (editing = true)}
        >{t("rebootServer")}</button
      >
    {/if}
  {/if}
  {#if error}<span role="alert" class="danger">{t(error)}</span>{/if}
</section>

<style>
  .reboot {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    align-items: center;
    max-width: 100%;
    overflow-wrap: anywhere;
    font-size: 14px;
  }
  form {
    padding: 16px;
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 10px;
    width: min(600px, 100%);
  }
  form p {
    margin: 8px 0 14px;
  }
  input {
    min-width: 0;
    max-width: 100%;
    flex: 1 1 175px;
  }
</style>
