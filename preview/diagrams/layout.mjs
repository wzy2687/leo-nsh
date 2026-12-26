import { DOMImplementation, DOMParser, XMLSerializer } from "@xmldom/xmldom";
import { instance } from "@viz-js/viz";
import { renderToString } from "@plantuml/core";
import "@plantuml/core/themes.js";
import { serve } from "./common.mjs";

// Share one Graphviz instance between DOT and PlantUML's layout engine.
let viz;
const graphviz = () => viz ??= instance();
globalThis.PLANTUML_VIZ = { instance: graphviz };

// The TeaVM renderer creates an SVG DOM and measures text via DOM canvas and
// SVG getBBox. Supply only those primitives, keeping rendering off the UI thread.
function setupDocument() {
  const doc = new DOMImplementation().createDocument(null, "body", null);
  doc.body = doc.documentElement;
  const ctx = new OffscreenCanvas(1, 1).getContext("2d");
  const create = doc.createElementNS.bind(doc);
  doc.createElement = name => name === "canvas" ? new OffscreenCanvas(1, 1) : create(null, name);
  doc.createElementNS = (ns, name) => {
    const node = create(ns, name);
    if (name === "svg") node.style = {};
    if (name === "text") node.getBBox = () => {
      ctx.font = node.getAttribute("font-size") + "px " + node.getAttribute("font-family");
      const m = ctx.measureText(node.textContent);
      return { x: 0, y: -m.actualBoundingBoxAscent, width: m.width,
        height: m.actualBoundingBoxAscent + m.actualBoundingBoxDescent };
    };
    return node;
  };
  Object.assign(self, { document: doc, window: { document: doc }, DOMParser, XMLSerializer });
}

serve(async ({ kind, source, dark }) => {
  if (kind === "plantuml") {
    if (/^\s*!(?:include|import|theme\s+\S+\s+from)/im.test(source)) {
      throw Error("离线预览不读取外部文件");
    }
    if (!self.document) setupDocument();
    const text = /^\s*@start/im.test(source) ? source : "@startuml\n" + source + "\n@enduml";
    return new Promise((resolve, reject) => renderToString(
      text.split(/\r?\n/), resolve, reject, { dark, maxSvgSize: 8192 },
    ));
  }
  const color = dark ? "#dee7f0" : "#243244";
  const defaults = { color, fontcolor: color, fontname: "sans-serif" };
  return (await graphviz()).renderString(source, {
    format: "svg", graphAttributes: { ...defaults, bgcolor: "transparent" },
    nodeAttributes: defaults, edgeAttributes: defaults,
  });
});
