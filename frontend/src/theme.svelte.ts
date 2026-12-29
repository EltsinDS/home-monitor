export const themes = [
  "dark",
  "light",
  "contrast",
  "contrastLight",
  "safeDark",
  "safeLight",
  "auto",
] as const;
type Theme = (typeof themes)[number];
const saved = localStorage.getItem("hm-theme");
export const appearance = $state({
  choice: themes.find((name) => name === saved) ?? ("dark" as Theme),
  palette: "dark",
});
