"use strict";
const main = document.querySelector("main");
const statusText = document.querySelector("#status");
const theme = document.querySelector("#theme");
const syncEditor = document.querySelector("#sync-editor");

// The loopback port changes with each preview. Keep preferences local to this session.
try { theme.value = sessionStorage.getItem("theme") || "github"; } catch {}
if (!theme.value) theme.value = "github";
document.documentElement.dataset.theme = theme.value;

let mermaidReady;
let diagramId = 0;
const diagramQueues = new Map();
const diagramSources = new WeakMap();

function loadMermaid() {
  return mermaidReady ??= new Promise((resolve, reject) => {
    const script = document.createElement("script");
    script.src = "mermaid.js";
    script.onload = () => resolve(window.mermaid);
    script.onerror = reject;
    document.head.append(script);
  });
}

async function mermaidSVG(source, variant) {
  const mermaid = await loadMermaid();
  mermaid.initialize({
    startOnLoad: false, securityLevel: "strict", suppressErrorRendering: true,
    theme: variant === "dark" ? "dark" : "default",
    htmlLabels: false, flowchart: { htmlLabels: false }, maxTextSize: 50000,
    secure: ["secure", "securityLevel", "startOnLoad", "maxTextSize", "maxEdges", "suppressErrorRendering", "htmlLabels"],
  });
  const { svg } = await mermaid.render("diagram" + ++diagramId, source);
  return svg;
}

function drawDiagram(pre, kind) {
  const source = pre.textContent;
  const variant = theme.value;
  // Each worker processes one diagram at a time. Unrelated engines run independently.
  const engine = { plantuml: "layout", graphviz: "layout", "vega-lite": "vega" }[kind] || kind;
  const queued = diagramQueues.get(engine) || Promise.resolve();
  const job = queued.then(async () => {
    if (!pre.isConnected || theme.value !== variant) return;
    const svg = kind === "mermaid" ? await mermaidSVG(source, variant)
      : await LeoMarkdown.renderDiagram(kind, source, variant === "dark");
    if (!pre.isConnected || theme.value !== variant) return;
    const img = new Image();
    img.className = "diagram";
    img.alt = (kind === "mermaid" ? "Mermaid" : kind) + " 图表";
    img.dataset.kind = kind;
    diagramSources.set(img, source);
    // A static SVG image keeps the diagram's CSS, IDs and links out of the document.
    img.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg);
    await img.decode();
    if (pre.isConnected && theme.value === variant) keepPosition(() => pre.replaceWith(img));
  }).catch(error => {
    if (!pre.isConnected || theme.value !== variant) return;
    const note = document.createElement("div");
    note.className = "diagram-error";
    note.textContent = kind + " 图表暂时无法渲染，已保留源码。";
    note.title = String(error.message || error).slice(0, 180);
    keepPosition(() => pre.before(note));
  });
  diagramQueues.set(engine, job);
}

function renderBody(body, { markdown, id, images }, previous) {
  try {
    const html = LeoMarkdown.render(markdown, id, images);
    body.replaceChildren(LeoMarkdown.purify.sanitize(html, {
      RETURN_DOM_FRAGMENT: true, ADD_ATTR: ["target"],
    }));
  } catch {
    const fallback = document.createElement("pre");
    fallback.textContent = markdown;
    body.replaceChildren(fallback);
    return;
  }
  for (const img of body.querySelectorAll("img")) {
    img.onerror = () => {
      const note = document.createElement("span");
      note.className = "image-missing";
      note.textContent = "图片不可用 · " + img.alt;
      img.replaceWith(note);
    };
  }
  // Editing prose next to a diagram should not flash its source or restart layout.
  const diagrams = previous?.querySelectorAll("img.diagram");
  let index = 0;
  for (const code of body.querySelectorAll("pre > code")) {
    const kind = LeoMarkdown.diagramKind(code);
    if (!kind) continue;
    const img = diagrams?.[index++];
    if (img?.dataset.kind === kind && diagramSources.get(img) === code.textContent) {
      code.parentElement.replaceWith(img);
    } else {
      code.parentElement.classList.add("diagram-source");
      drawDiagram(code.parentElement, kind);
    }
  }
}

// Only explicit navigation goes back to the editor. Serialize requests so a
// slower click cannot arrive after a newer one, and skip intermediate clicks.
let queued, sending = false;
syncEditor.onchange = () => {
  if (!syncEditor.checked) queued = undefined;
};
async function sendSelection(id) {
  if (!syncEditor.checked) return;
  queued = id;
  if (sending) return;
  sending = true;
  try {
    while (queued !== undefined) {
      const next = queued;
      queued = undefined;
      const response = await fetch("select/" + next, {
        method: "POST", mode: "same-origin", referrerPolicy: "same-origin",
        headers: { "X-LeoNSH-Preview": "select" },
      });
      if (!response.ok) throw new Error("Selection unavailable");
    }
  } catch {
    if (syncEditor.checked) {
      statusText.textContent = "定位未同步";
      statusText.className = "";
    }
  } finally {
    sending = false;
  }
}

// Each view manages its own selection and scroll position.
function startPreview(update, onThemeChange) {
  theme.addEventListener("change", () => {
    document.documentElement.dataset.theme = theme.value;
    try { sessionStorage.setItem("theme", theme.value); } catch {}
    onThemeChange();
  });
  const events = new EventSource("events");
  events.onmessage = event => {
    update(JSON.parse(event.data));
    statusText.textContent = "实时预览";
    statusText.className = "live";
  };
  events.onerror = () => {
    statusText.textContent = "连接已断开";
    statusText.className = "";
  };
}
