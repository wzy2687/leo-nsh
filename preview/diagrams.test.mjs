import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { diagramKind } from "./diagrams/index.mjs";
import { render } from "./render.mjs";

const outline = readFileSync(new URL("../docs/professional-diagrams.leo", import.meta.url), "utf8").replaceAll("\r\n", "\n");
const samples = new Map([...outline.matchAll(/```([\w.-]+)\n([\s\S]*?)\n```/g)].map(([, kind, source]) => [kind, source]));

test("all diagram fences and aliases keep their original source", () => {
  assert.equal(samples.size, 9);
  for (const [name, source] of samples) {
    assert(diagramKind({ classList: ["language-" + name] }));
    const html = render("```" + name + "\n" + source + "\n```", 1);
    assert(html.includes('class="language-' + name + '"'));
    assert.doesNotMatch(html, /hljs|<script|<mxCell/);
  }
  for (const [name, kind] of [["PUML", "plantuml"], ["dot", "graphviz"], ["json-canvas", "canvas"],
    ["draw.io", "drawio"], ["vegalite", "vega-lite"], ["json", undefined]]) {
    assert.equal(diagramKind({ classList: ["language-" + name] }), kind);
  }
});

// Exercise the real engines using the same request/response contract as the offline workers.
async function engine(file) {
  const worker = globalThis.self = {};
  await import("./diagrams/" + file + ".mjs");
  return async (kind, source) => {
    let result;
    worker.postMessage = message => { result = message; };
    await worker.onmessage({ data: { kind, source, dark: false } });
    return result;
  };
}

test("DOT uses Graphviz, rejects incomplete input and recovers", async () => {
  const draw = await engine("layout");
  assert((await draw("graphviz", "digraph { a ->")).error);
  assert.match((await draw("graphviz", samples.get("dot"))).svg, /查询服务/);
  assert((await draw("plantuml", "!include private.puml")).error);
});

test("Vega supports local expressions and disallows external data", async () => {
  const draw = await engine("vega");
  assert.match((await draw("vega-lite", samples.get("vega-lite"))).svg, /绘制/);
  assert.match((await draw("vega", samples.get("vega"))).svg, /role-mark/);
  const remote = JSON.stringify({ mark: "line", data: { url: "https://example.org/chart.csv" } });
  assert.match((await draw("vega-lite", remote)).error, /内联数据/);
});

test("ECharts renders JSON only and recovers after a partial edit", async () => {
  const draw = await engine("echarts");
  for (const bad of ["{", "alert(1)", '{"__proto__":{}}', '{"series":{"constructor":{}}}']) {
    assert((await draw("echarts", bad)).error);
  }
  assert.match((await draw("echarts", samples.get("echarts"))).svg, /周五/);
});
