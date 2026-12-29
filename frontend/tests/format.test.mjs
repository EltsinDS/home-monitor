import test from "node:test";
import assert from "node:assert/strict";
import { chartFormatter } from "../src/format.ts";

test("chart readings and summaries use at most two fraction digits for percentages", () => {
  for (const locale of ["ru", "en", "fr", "es", "pt", "de", "ja", "zh"]) {
    const display = chartFormatter(locale);
    assert.equal(display(1.1014, "%"), (1.1).toLocaleString(locale) + " %");
    assert.equal(display(88.669, "%"), (88.67).toLocaleString(locale) + " %");
    assert.equal(display(100, "%"), "100 %");
    assert.equal(display(null, "%"), "—");
  }
});

test("tiny values keep their sign and other units keep precision", () => {
  const display = chartFormatter("ru");
  assert.equal(display(0, "%"), "0 %");
  assert.equal(display(0.001, "%"), "<0,01 %");
  assert.equal(display(-0.001, "%"), ">-0,01 %");
  assert.equal(display(60.75, "°C"), "60,75 °C");
  assert.equal(display(0.000125, "Mbps"), "0,000125 Mbps");
});
