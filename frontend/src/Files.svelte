<script lang="ts">
  import { onMount } from "svelte";
  import { get, send, request, url } from "./api";
  import { bytes, dash } from "./format";
  import type { FileRoot, FileList, FileEntry, T, Preferences } from "./types";
  let {
    t,
    locale,
    preferences,
  }: { t: T; locale: string; preferences: Preferences } = $props();
  let roots = $state<FileRoot[]>([]),
    root = $state<FileRoot | null>(null),
    path = $state(""),
    listing = $state<FileList | null>(null),
    search = $state(""),
    message = $state(""),
    busy = $state(false);
  let uploadInput = $state<HTMLInputElement>();
  let sequence = 0;
  let parts = $derived(path ? path.split("/") : []),
    entries = $derived(
      (listing?.entries || []).filter((e) =>
        e.name.toLocaleLowerCase().includes(search.toLocaleLowerCase()),
      ),
    );
  let dialog: HTMLDialogElement;
  let operation = $state<"mkdir" | "rename" | "delete" | "preview">("mkdir"),
    selected = $state(""),
    name = $state(""),
    preview = $state("");
  const location = (name?: string) => ({
    root: root!.id,
    path: [path, name].filter(Boolean).join("/"),
  });
  async function load(next: FileRoot | null, newPath = "") {
    const id = ++sequence;
    root = next;
    path = newPath;
    search = "";
    message = "";
    listing = null;
    if (!next) {
      busy = false;
      return;
    }
    busy = true;
    try {
      const result = await get<FileList>("api/files/list", {
        root: next.id,
        path: newPath,
      });
      if (id === sequence) listing = result;
    } catch (e) {
      if (id === sequence)
        message = e instanceof Error ? e.message : t("fileError");
    } finally {
      if (id === sequence) busy = false;
    }
  }
  async function init() {
    try {
      roots = await get<FileRoot[]>("api/files/roots");
      const start = roots.find((r) => r.id === preferences.file_start_root);
      if (start) await load(start);
    } catch (e) {
      message = e instanceof Error ? e.message : t("fileError");
    }
  }
  onMount(() => {
    void init();
    return () => {
      sequence++;
    };
  });
  function open(op: typeof operation, entry = "") {
    operation = op;
    selected = entry;
    name = op === "rename" ? entry : "";
    preview = "";
    dialog.showModal();
  }
  async function submit() {
    if (!root) return;
    if (operation === "preview") {
      dialog.close();
      return;
    }
    if (operation !== "delete" && !name.trim()) return;
    try {
      await send("api/files/operation", {
        ...location(),
        operation,
        name: operation === "mkdir" ? name : selected,
        new_name: operation === "rename" ? name : null,
      });
      dialog.close();
      await load(root, path);
    } catch (e) {
      message = e instanceof Error ? e.message : t("fileError");
      dialog.close();
    }
  }
  async function upload(event: Event) {
    const files = (event.currentTarget as HTMLInputElement).files;
    if (!files || !root) return;
    const nowRoot = root,
      nowPath = path;
    busy = true;
    message = "";
    try {
      for (const file of files)
        await request(
          "api/files/upload",
          { method: "PUT", body: file },
          { root: nowRoot.id, path: nowPath, name: file.name },
        );
      await load(nowRoot, nowPath);
    } catch (e) {
      message = e instanceof Error ? e.message : t("fileError");
    } finally {
      busy = false;
      if (uploadInput) uploadInput.value = "";
    }
  }
  async function showPreview(entry: FileEntry) {
    open("preview", entry.name);
    if ((entry.size || 0) > 512 * 1024) {
      preview = t("previewUnavailable");
      return;
    }
    try {
      const result = await request(
        "api/files/download",
        {},
        location(entry.name),
      );
      const length = Number(result.headers.get("content-length"));
      if (!result.body || length > 512 * 1024) {
        await result.body?.cancel();
        preview = t("previewUnavailable");
        return;
      }
      const reader = result.body.getReader();
      const decoder = new TextDecoder();
      let count = 0;
      let text = "";
      try {
        while (true) {
          const { value, done } = await reader.read();
          if (done) break;
          count += value.length;
          if (count > 512 * 1024) {
            await reader.cancel();
            preview = t("previewUnavailable");
            return;
          }
          text += decoder.decode(value, { stream: true });
        }
        preview = text + decoder.decode();
      } finally {
        reader.releaseLock();
      }
    } catch (e) {
      preview = e instanceof Error ? e.message : t("previewUnavailable");
    }
  }
</script>

<div class="section-heading">
  <div>
    <h2>{t("files")}</h2>
    <p>{t("fileRootsHelp")}</p>
  </div>
</div>
<div class="file-toolbar panel file-location">
  <div class="breadcrumbs">
    <button onclick={() => load(null)}>{t("home")}</button>{#if root}<span
        >/</span
      ><button onclick={() => load(root)}>{root.label}</button
      >{#each parts as part, i}<span>/</span><button
          onclick={() => load(root, parts.slice(0, i + 1).join("/"))}
          >{part}</button
        >{/each}{/if}
  </div>
  {#if root}<div class="button-row">
      <button
        class="quiet-button"
        onclick={() =>
          path ? load(root, parts.slice(0, -1).join("/")) : load(null)}
        >{t("up")}</button
      >{#if listing?.writable}<button
          class="quiet-button"
          onclick={() => open("mkdir")}>{t("newFolder")}</button
        ><button
          class="primary-button"
          disabled={busy}
          onclick={() => uploadInput?.click()}>{t("upload")}</button
        ><input
          type="file"
          multiple
          hidden
          bind:this={uploadInput}
          onchange={upload}
        />{/if}<button
        class="quiet-button"
        disabled={busy}
        onclick={() => load(root, path)}>{t("refresh")}</button
      >
    </div>{/if}
</div>
{#if message}<p class="notice" role="alert">{message}</p>{/if}
{#if !root}<div class="grid hardware roots">
    {#each roots as item (item.id)}<button
        class="card root-card"
        onclick={() => load(item)}
        ><span class="folder-icon">▰</span><strong>{item.label}</strong><span
          class="subtitle">{item.writable ? t("files") : t("readOnly")}</span
        ></button
      >{:else}<p class="muted">{t("fileDisabled")}</p>{/each}
  </div>{:else if busy && !listing}<p class="muted">
    {t("connecting")}
  </p>{:else if listing}
  <div class="row-between file-search">
    <input
      type="search"
      bind:value={search}
      placeholder={t("search")}
      aria-label={t("search")}
    /><span class="muted">{entries.length} / {listing.entries.length}</span>
  </div>
  {#if listing.truncated}<p class="notice">{t("limit")}</p>{/if}
  <div class="table-wrap">
    <table class="file-table">
      <thead
        ><tr
          ><th>{t("name")}</th><th>{t("size")}</th><th>{t("modified")}</th><th
            >{t("actions")}</th
          ></tr
        ></thead
      ><tbody
        >{#each entries as entry (entry.name)}<tr
            ><td
              >{#if entry.kind === "directory"}<button
                  class="file-name link"
                  onclick={() => load(root, location(entry.name).path)}
                  >▰ {entry.name}</button
                >{:else if entry.kind === "file"}<button
                  class="file-name link"
                  onclick={() => showPreview(entry)}>▤ {entry.name}</button
                >{:else}<span class="file-name">↗ {entry.name}</span>{/if}</td
            ><td>{bytes(entry.size, locale)}</td><td
              >{entry.modified
                ? new Date(entry.modified * 1000).toLocaleString(locale)
                : dash}</td
            ><td
              ><div class="row-actions">
                {#if entry.kind === "file"}<a
                    class="quiet-button"
                    href={url(
                      "api/files/download",
                      location(entry.name),
                    ).toString()}
                    download={entry.name}>{t("download")}</a
                  >{/if}{#if listing.writable}<button
                    onclick={() => open("rename", entry.name)}
                    >{t("rename")}</button
                  ><button
                    class="danger"
                    onclick={() => open("delete", entry.name)}
                    >{t("remove")}</button
                  >{/if}
              </div></td
            ></tr
          >{:else}<tr><td colspan="4" class="empty">{t("emptyFolder")}</td></tr
          >{/each}</tbody
      >
    </table>
  </div>{/if}
<dialog bind:this={dialog}>
  <form
    onsubmit={(e) => {
      e.preventDefault();
      void submit();
    }}
  >
    <div class="dialog-header">
      <h3>
        {operation === "mkdir"
          ? t("newFolder")
          : operation === "rename"
            ? t("rename")
            : operation === "delete"
              ? t("remove")
              : selected}
      </h3>
      <button type="button" class="quiet-button" onclick={() => dialog.close()}
        >{t("close")}</button
      >
    </div>
    {#if operation === "preview"}<pre>{preview}</pre>{:else if operation === "delete"}<p
      >
        {t("confirmDelete")}
        {selected}
      </p>{:else}<label
        >{t("newName")}<input
          bind:value={name}
          required
          maxlength="255"
        /></label
      >{/if}{#if operation !== "preview"}<div class="dialog-actions">
        <button
          type="button"
          class="quiet-button"
          onclick={() => dialog.close()}>{t("cancel")}</button
        ><button class="primary-button" type="submit">{t("confirm")}</button>
      </div>{/if}
  </form>
</dialog>
