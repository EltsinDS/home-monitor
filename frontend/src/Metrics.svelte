<script lang="ts">
  let {
    items,
  }: {
    items: { label: string; value: string; note?: string; tone?: string }[];
  } = $props();
</script>

<div class="numbers">
  {#each items as item}<div class="metric">
      <div class="number-label">{item.label}</div>
      <div class="number {item.tone || ''}">{item.value}</div>
      {#if item.note}<div class="note">{item.note}</div>{/if}
    </div>{/each}
</div>
