<script lang="ts">
  import { onMount } from "svelte";
  import { Terminal } from "@xterm/xterm";
  import { FitAddon } from "@xterm/addon-fit";
  import "@xterm/xterm/css/xterm.css";
  import { send, wsUrl } from "./api";
  import type { T } from "./types";
  let { t }: { t: T } = $props();
  let holder: HTMLDivElement;
  let terminal: Terminal;
  let fit: FitAddon;
  let socket: WebSocket | null = null;
  let status = $state<"idle" | "connecting" | "connected">("idle"),
    message = $state("");
  let serial = 0;
  function resize() {
    if (!holder?.clientWidth) return;
    try {
      fit.fit();
      if (socket?.readyState === WebSocket.OPEN)
        socket.send(JSON.stringify([terminal.cols, terminal.rows]));
    } catch {}
  }
  function close() {
    serial++;
    socket?.close();
    socket = null;
    status = "idle";
  }
  async function connect() {
    close();
    const id = serial;
    status = "connecting";
    message = "";
    try {
      const { ticket } = await send<{ ticket: string }>(
        "api/terminal/ticket",
        {},
      );
      if (id !== serial) return;
      const ws = new WebSocket(wsUrl("api/terminal/ws", { ticket }));
      socket = ws;
      ws.binaryType = "arraybuffer";
      ws.onopen = () => {
        if (id !== serial) return;
        status = "connected";
        terminal.clear();
        resize();
        terminal.focus();
      };
      ws.onmessage = (event) => {
        if (id !== serial) return;
        if (typeof event.data === "string") message = event.data;
        else terminal.write(new Uint8Array(event.data));
      };
      ws.onerror = () => {
        if (id === serial) message = t("terminalUnavailable");
      };
      ws.onclose = () => {
        if (id === serial) {
          status = "idle";
          socket = null;
          terminal.writeln("\r\n[" + t("terminalClosed") + "]");
        }
      };
    } catch (e) {
      if (id === serial) {
        status = "idle";
        message = e instanceof Error ? e.message : t("terminalUnavailable");
      }
    }
  }
  onMount(() => {
    terminal = new Terminal({
      cursorBlink: true,
      fontFamily: "ui-monospace, SFMono-Regular, Menlo, monospace",
      fontSize: 14,
      scrollback: 3000,
      theme: {
        background: "#0b1016",
        foreground: "#e5eaf0",
        cursor: "#57d3a0",
        selectionBackground: "#354d63",
      },
    });
    fit = new FitAddon();
    terminal.loadAddon(fit);
    terminal.open(holder);
    const observer = new ResizeObserver(resize);
    observer.observe(holder);
    const data = terminal.onData((value) => {
      if (socket?.readyState === WebSocket.OPEN)
        socket.send(new TextEncoder().encode(value));
    });
    resize();
    return () => {
      close();
      observer.disconnect();
      data.dispose();
      terminal.dispose();
    };
  });
</script>

<div class="section-heading">
  <div>
    <h2>{t("terminal")}</h2>
    <p>{t("terminalHelp")}</p>
  </div>
  <span class="badge {status === 'connected' ? 'good' : ''}"
    >{t(status === "idle" ? "disconnected" : status)}</span
  >
</div>
<div class="panel terminal-panel">
  <div class="button-row">
    <button
      class="primary-button"
      disabled={status !== "idle"}
      onclick={connect}>{t("connect")}</button
    ><button class="quiet-button" disabled={status === "idle"} onclick={close}
      >{t("disconnect")}</button
    ><button class="quiet-button" onclick={() => terminal?.clear()}
      >{t("clear")}</button
    >
  </div>
  {#if message}<p class="notice">{message}</p>{/if}
  <div class="terminal-host" bind:this={holder}></div>
</div>
