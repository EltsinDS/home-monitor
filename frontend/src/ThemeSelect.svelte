<script lang="ts">
  import type { T } from "./types";
  import { appearance, themes } from "./theme.svelte";
  let { t }: { t: T } = $props();
  $effect(() => {
    const choice = appearance.choice;
    const media = matchMedia("(prefers-color-scheme: light)");
    function apply() {
      const palette =
        choice === "auto" ? (media.matches ? "light" : "dark") : choice;
      const root = document.documentElement;
      root.dataset.theme = palette;
      appearance.palette = palette;
      document
        .querySelector('meta[name="theme-color"]')
        ?.setAttribute(
          "content",
          getComputedStyle(root).getPropertyValue("--bg").trim(),
        );
    }
    apply();
    localStorage.setItem("hm-theme", choice);
    if (choice === "auto") media.addEventListener("change", apply);
    return () => media.removeEventListener("change", apply);
  });
</script>

<select
  class="theme-select"
  aria-label={t("theme")}
  title={t("theme")}
  bind:value={appearance.choice}
>
  {#each themes as name}
    <option value={name}>{t("theme_" + name)}</option>
  {/each}
</select>
