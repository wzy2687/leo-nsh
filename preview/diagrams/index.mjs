// Tokens are mapped to fixed local assets. Never construct paths from the document.
const aliases = new Map([
  ["mermaid", "mermaid"], ["plantuml", "plantuml"], ["puml", "plantuml"],
  ["dot", "graphviz"], ["graphviz", "graphviz"], ["vega", "vega"],
  ["vega-lite", "vega-lite"], ["vegalite", "vega-lite"], ["echarts", "echarts"],
  ["infographic", "infographic"], ["drawio", "drawio"], ["draw.io", "drawio"],
  ["canvas", "canvas"], ["json-canvas", "canvas"], ["jsoncanvas", "canvas"],
]);
export const diagramLanguages = Array.from(aliases.keys());
export function diagramKind(code) {
  for (const name of code.classList) {
    if (name.startsWith("language-")) return aliases.get(name.slice(9).toLowerCase());
  }
}

const workers = new Map();
function runWorker(file, data) {
  return new Promise((resolve, reject) => {
    let worker = workers.get(file);
    if (!worker) {
      worker = new Worker(file);
      workers.set(file, worker);
    }
    const timer = setTimeout(() => stop("图表渲染超时"), 12000);
    function stop(message) {
      clearTimeout(timer);
      worker.terminate();
      workers.delete(file);
      reject(Error(message));
    }
    worker.onerror = e => stop(e.message || "无法加载图表引擎");
    worker.onmessage = ({ data: { error, svg } }) => {
      clearTimeout(timer);
      if (error) reject(Error(error));
      else resolve(svg);
    };
    worker.postMessage(data);
  });
}

export async function renderDiagram(kind, source, dark) {
  if (source.length > 256000) throw Error("图表源码过大");
  const data = { kind, source: source.trim(), dark };
  switch (kind) {
    case "graphviz": case "plantuml": return runWorker("layout.js", data);
    case "vega": case "vega-lite": return runWorker("vega.js", data);
    case "echarts": return runWorker("echarts.js", data);
    case "drawio": case "canvas": return (await import("./boards.js")).render(data);
    case "infographic": return (await import("./infographic.js")).render(data);
    default: throw Error("未知的图表类型");
  }
}
