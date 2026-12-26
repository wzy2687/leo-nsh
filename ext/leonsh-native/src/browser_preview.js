"use strict";
const main = document.querySelector("main");
const nav = document.querySelector("nav");
const statusText = document.querySelector("#status");
const theme = document.querySelector("#theme");
const nodes = new Map();
let active;
let selectedId;
let lastScrollY = window.scrollY;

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

// A diagram or theme above the viewport can change height after the SSE update.
function keepPosition(change) {
  const anchor = currentSection();
  const top = anchor?.getBoundingClientRect().top;
  const scrolled = window.scrollY > 0;
  change();
  if (anchor && scrolled) {
    window.scrollBy(0, anchor.getBoundingClientRect().top - top);
    lastScrollY = window.scrollY;
  }
}

theme.addEventListener("change", () => keepPosition(() => {
  document.documentElement.dataset.theme = theme.value;
  try { sessionStorage.setItem("theme", theme.value); } catch {}
  for (const { section, item } of nodes.values()) {
    if (section.querySelector(".diagram, .diagram-source")) renderBody(section.lastElementChild, item);
  }
}));

function currentSection() {
  let current = main.firstElementChild;
  while (current?.nextElementSibling?.getBoundingClientRect().top <= 85) {
    current = current.nextElementSibling;
  }
  return current;
}

function highlight(section = currentSection()) {
  lastScrollY = window.scrollY;
  const link = nodes.get(section?.id)?.link;
  if (link === active) return;
  active?.removeAttribute("aria-current");
  active = link;
  active?.setAttribute("aria-current", "location");
  if (active && (active.offsetTop < nav.scrollTop || active.offsetTop + active.offsetHeight > nav.scrollTop + nav.clientHeight)) {
    nav.scrollTop = active.offsetTop - nav.clientHeight / 2;
  }
}

function follow(section) {
  const { top, bottom, height } = section.getBoundingClientRect();
  const start = document.querySelector("header").getBoundingClientRect().bottom;
  const end = window.innerHeight;
  // Reveal a short chapter in full. Keep the reader's place inside long chapters.
  const visible = Math.min(bottom, end) - Math.max(top, start);
  const needed = height <= end - start - 24 ? height : 80;
  if (visible + 1 < needed) {
    section.scrollIntoView({ block: "start", behavior: "instant" });
  }
  // At the end of the document the chapter may never reach the top of the viewport.
  highlight(section);
}

// Keep the actual elements, including selections and horizontal scroll in other sections.
function arrange(parent, children) {
  let next = parent.firstElementChild;
  for (const child of children) {
    if (next !== child) parent.insertBefore(child, next);
    else next = next.nextElementSibling;
  }
}

function update({ order, changed, selected }) {
  const anchor = currentSection();
  const top = anchor?.getBoundingClientRect().top;
  if (order) {
    const keep = new Set(order.map(String));
    for (const [id, node] of nodes) {
      if (keep.has(id)) continue;
      node.section.remove();
      node.link.remove();
      nodes.delete(id);
    }
  }
  let refreshNav = false;
  for (const item of changed) {
    const { id, title, depth } = item;
    const key = String(id);
    if (!nodes.has(key)) {
      const section = document.createElement("section");
      section.id = key;
      const link = document.createElement("a");
      link.href = "#" + key;
      nodes.set(key, { section, link });
    }
    const node = nodes.get(key);
    node.item = item;
    const { section, link } = node;
    if (!!link.textContent !== !!title) refreshNav = true;
    link.textContent = title;
    link.style.paddingLeft = (10 + Math.min(depth, 6) * 13) + "px";
    if (!title) link.remove();
    const heading = document.createElement(depth ? "h" + Math.min(depth, 6) : "div");
    if (!depth) {
      heading.className = "title";
      document.title = (title || "Markdown") + " · LeoNSH";
      document.querySelector("#name").textContent = title;
    }
    heading.textContent = title;
    const body = document.createElement("div");
    renderBody(body, item, section);
    section.replaceChildren(...(title ? [heading, body] : [body]));
  }
  if (order) arrange(main, order.map(id => nodes.get(String(id)).section));
  if (order || refreshNav) {
    const links = Array.from(main.children, section => nodes.get(section.id).link);
    arrange(nav, links.filter(a => a.textContent));
  }
  if (anchor?.isConnected && window.scrollY > 0) {
    window.scrollBy(0, anchor.getBoundingClientRect().top - top);
  }
  const section = nodes.get(String(selected))?.section;
  if (section && (selected !== selectedId || changed.some(s => s.id === selected))) {
    follow(section);
  } else if (!active?.isConnected || !section) {
    highlight();
  }
  selectedId = selected;
}

window.addEventListener("scroll", () => {
  // Ignore the scroll event queued by follow() itself.
  if (window.scrollY !== lastScrollY) highlight();
}, { passive: true });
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
