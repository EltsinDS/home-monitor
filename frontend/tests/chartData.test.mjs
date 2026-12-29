import test from "node:test";
import assert from "node:assert/strict";
import { chartData } from "../src/chartData.ts";

const series = [{ key: "test", label: "test", color: "blue", scale: 0.5 }];
const history = {
  start: 0,
  end: 79,
  step: 20,
  series: {
    test: [
      [0, 4],
      [40, 10],
    ],
  },
};

test("count-weighted average, real peak time, scaled values and missing buckets", () => {
  const result = chartData(
    {
      ...history,
      stats: {
        test: [
          [0, 12, 15, 3],
          [10, 10, 40, 1],
        ],
      },
    },
    series,
  );
  const [row] = result.rows;
  assert.equal(result.latest, 2);
  assert.deepEqual(row.mean, [2, null, 5, null]);
  assert.deepEqual(row.high, [6, null, 5, null]);
  assert.deepEqual(row.low, [0, null, 5, null]);
  assert.deepEqual(row.peakTime, [15, null, 40, null]);
  assert.deepEqual(row.summary, { min: 0, max: 6, peak: 15, average: 2.75 });
});
test("older responses and absent metrics do not invent peaks", () => {
  const [row, empty] = chartData(history, [
    ...series,
    { ...series[0], key: "absent" },
  ]).rows;
  assert.equal(row.summary, null);
  assert.equal(empty.available, false);
  assert.equal(empty.summary, null);
});
