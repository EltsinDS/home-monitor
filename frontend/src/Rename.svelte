<script lang="ts">
  import type { Rename, T } from "./types";
  let {
    id,
    label,
    editable,
    rename,
    t,
  }: { id: string; label: string; editable: boolean; rename: Rename; t: T } =
    $props();
</script>

{#if editable}<button
    class="icon-button"
    type="button"
    title={t("rename")}
    aria-label={`${t("rename")} ${label}`}
    onclick={() => rename(id, label)}>✎</button
  >{/if}
