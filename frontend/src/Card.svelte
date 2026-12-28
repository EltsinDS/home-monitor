<script lang="ts">
  import type { Snippet } from "svelte";
  let {
    title,
    subtitle = "",
    badge = "",
    tone = "",
    children,
    action,
  }: {
    title: string;
    subtitle?: string;
    badge?: string;
    tone?: string;
    children: Snippet;
    action?: Snippet;
  } = $props();
</script>

<article class="card">
  <div class="card-head">
    <div class="card-heading">
      <h3>{title}</h3>
      {#if subtitle}<p class="subtitle">{subtitle}</p>{/if}
    </div>
    <div class="card-actions">
      {#if badge}<span class="badge {tone}">{badge}</span
        >{/if}{#if action}{@render action()}{/if}
    </div>
  </div>
  {@render children()}
</article>
