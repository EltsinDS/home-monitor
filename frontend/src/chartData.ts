import type { History, Series } from "./types";

export function chartData(history: History, series: Series[]) {
  const { start, end, step } = history;
  // Include empty buckets, even when every sensor was missing at the same time.
  const times = Array.from(
    { length: Math.floor((end - start) / step) + 1 },
    (_, i) => start + i * step,
  );
  let latest = 0;
  const rows = series.map((s) => {
    const values = history.series[s.key] ?? [];
    const detail = history.stats?.[s.key];
    const scale = s.scale ?? 1;
    const empty = () => times.map((): number | null => null);
    const mean = empty(),
      low = empty(),
      high = empty(),
      peakTime = empty();
    let min = Infinity,
      max = -Infinity,
      peak = 0,
      sum = 0,
      count = 0;
    values.forEach(([time, value], i) => {
      const idx = (time - start) / step;
      latest = Math.max(latest, idx);
      mean[idx] = value * scale;
      const stats = detail?.[i];
      if (!stats) return;
      const [lo, hi, at, n] = stats;
      low[idx] = lo * scale;
      high[idx] = hi * scale;
      peakTime[idx] = at;
      min = Math.min(min, lo * scale);
      if (hi * scale > max) {
        max = hi * scale;
        peak = at;
      }
      sum += value * scale * n;
      count += n;
    });
    return {
      ...s,
      mean,
      low,
      high,
      peakTime,
      available: values.length > 0,
      summary: count ? { min, max, peak, average: sum / count } : null,
    };
  });
  return { start, end, step, times, latest, rows };
}
export type ChartData = ReturnType<typeof chartData>;
