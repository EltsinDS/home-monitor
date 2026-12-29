export const dash = "—";
export const colors = {
  green: "green",
  blue: "blue",
  amber: "amber",
  red: "red",
};
export const fmt = (n: number | null | undefined, d = 1, locale = "en") =>
  typeof n === "number" && Number.isFinite(n)
    ? n.toLocaleString(locale, {
        minimumFractionDigits: d,
        maximumFractionDigits: d,
      })
    : dash;
export const qty = (
  n: number | null | undefined,
  unit: string,
  d = 1,
  locale = "en",
) =>
  typeof n === "number" && Number.isFinite(n)
    ? `${fmt(n, d, locale)} ${unit}`
    : dash;
export function bytes(n: number | null | undefined, locale = "en") {
  if (typeof n !== "number" || !Number.isFinite(n)) return dash;
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let i = 0;
  while (n >= 1024 && i < units.length - 1) {
    n /= 1024;
    i++;
  }
  return qty(n, units[i], i ? 1 : 0, locale);
}
export const rate = (n: number | null | undefined, locale = "en") =>
  n == null ? dash : `${bytes(n, locale)}/s`;
export const speed = (n: number | null | undefined, locale = "en") =>
  n == null
    ? dash
    : n >= 1e6
      ? qty(n / 1e6, "Mbps", 2, locale)
      : qty(n / 1e3, "Kbps", 1, locale);
export const uptime = (n: number | null | undefined) =>
  n == null
    ? dash
    : `${Math.floor(n / 86400)}d ${Math.floor(n / 3600) % 24}h ${Math.floor(n / 60) % 60}m`;

// Keep decimal percentages distinct from thousands in comma-decimal locales.
export function chartFormatter(locale: string) {
  const ordinary = new Intl.NumberFormat(locale, {
    maximumSignificantDigits: 4,
  });
  const percent = new Intl.NumberFormat(locale, { maximumFractionDigits: 2 });
  return (value: number | null, unit: string) => {
    if (value == null || !Number.isFinite(value)) return dash;
    if (unit === "%") {
      if (value !== 0 && Math.abs(value) < 0.01) {
        return value > 0
          ? `<${percent.format(0.01)} %`
          : `>${percent.format(-0.01)} %`;
      }
      return `${percent.format(value)} %`;
    }
    return ordinary.format(value) + (unit ? " " + unit : "");
  };
}
