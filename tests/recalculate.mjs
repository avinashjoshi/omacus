// Build the web engine as in AGENTS.md. Input: examples/recalculate.rs --json.
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import assert from "node:assert/strict";

const samples = Number(process.argv[2] || 31);
const pkg = resolve(process.argv[3] || "site/app/pkg");
const { default: init, Calc } = await import(pathToFileURL(`${pkg}/omacus_web.js`));
await init({ module_or_path: readFileSync(`${pkg}/omacus_web_bg.wasm`) });
const steps = readFileSync(0, "utf8").trim().split("\n").map(JSON.parse);
console.log("sample,runner,sheet,step,ms,lines,last");
for (const name of new Set(steps.map((s) => s.name))) {
  for (let sample = -2; sample <= samples; sample++) {
    const calc = new Calc();
    calc.setRates('{"USD":1,"EUR":0.9}');
    calc.evaluateSheet("warm", "1 + 1");
    for (const { step, pages } of steps.filter((s) => s.name === name)) {
      const { handle, text } = pages[0];
      const start = performance.now();
      let out;
      let slices = 0;
      do {
        out = JSON.parse(calc.evaluateSheetForWith(handle, handle, text, JSON.stringify(pages), 50));
        assert(++slices < 1000, `${name}/${step}: did not finish`);
      } while (!out.done);
      const ms = performance.now() - start;
      assert.equal(out.results.length, text.split("\n").length);
      assert(!out.results.some((r) => r.kind === "none"), `${name}/${step}`);
      if (sample > 0) {
        console.log([sample, "wasm", name, step, ms.toFixed(6), out.results.length, JSON.stringify(out.results.at(-1).display)].join(","));
      }
    }
    calc.free();
  }
}
