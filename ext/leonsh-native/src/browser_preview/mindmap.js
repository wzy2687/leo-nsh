"use strict";
const byId = id => document.getElementById(id);
const canvas = byId("canvas");
const tree = byId("tree");
const back = byId("back");
const syncEditor = byId("sync-editor");
const nodes = new Map();
const collapsed = new Set();
const trail = [];
const view = { x: 0, y: 0, scale: 1, fit: true };
let root, current, editorSelection, sequence;
let width = 0, height = 0;
const clamp = (value, min, max) => Math.max(min, Math.min(max, value));
const label = node => node.item.title || "未命名节点";

// The note scrolls independently. Async charts must never pan the map.
function keepPosition(change) {
  const y = main.scrollTop;
  change();
  main.scrollTop = y;
}

function showNote(reset) {
  const y = reset ? 0 : main.scrollTop;
  const heading = document.createElement("div");
  heading.className = "title";
  heading.textContent = label(current);
  const body = document.createElement("div");
  if (current.item.markdown.trim()) {
    renderBody(body, current.item, reset ? null : main);
  } else {
    body.className = "empty";
    body.textContent = "这个节点还没有正文。";
  }
  main.replaceChildren(heading, body);
  main.scrollTop = y;
}

function showPath() {
  const path = byId("path");
  path.replaceChildren();
  const parents = [];
  for (let p = current.parent; p && parents.length < 2; p = p.parent) parents.unshift(p);
  for (const p of parents) {
    const link = document.createElement("button");
    link.textContent = link.title = label(p);
    link.onclick = () => navigate(p);
    path.append(link, "›");
  }
  const end = document.createElement("span");
  end.textContent = end.title = label(current);
  path.append(end);
  back.disabled = !trail.length;
}

function transform() {
  tree.style.transform = "translate(" + view.x + "px," + view.y + "px) scale(" + view.scale + ")";
  byId("zoom").textContent = Math.round(view.scale * 100) + "%";
}

function zoom(scale, x = canvas.clientWidth / 2, y = canvas.clientHeight / 2) {
  scale = clamp(scale, .05, 2.5);
  view.fit = false;
  view.x = x - (x - view.x) * scale / view.scale;
  view.y = y - (y - view.y) * scale / view.scale;
  view.scale = scale;
  transform();
}

function reveal(node, center = false) {
  const { scale } = view;
  const w = canvas.clientWidth, h = canvas.clientHeight - 52;
  const x = node.x * scale, y = node.y * scale;
  const right = x + node.w * scale, half = node.h * scale / 2;
  if (center || right - x > w - 48) view.x = (w - right - x) / 2;
  else view.x = clamp(view.x, 24 - x, w - 24 - right);
  if (center || half * 2 > h - 36) view.y = h / 2 - y;
  else view.y = clamp(view.y, 18 + half - y, h - 18 - half - y);
  transform();
}

function fit(all = true) {
  if (!current) return;
  const w = canvas.clientWidth, h = canvas.clientHeight - 52;
  // Large trees start at a readable scale. Fit explicitly to see every branch.
  view.scale = clamp(Math.min((w - 58) / width, (h - 40) / height), all ? .01 : .73, 1);
  view.x = (w - width * view.scale) / 2;
  view.y = (h - height * view.scale) / 2;
  view.fit = true;
  reveal(current);
}

function makeNode(node) {
  const box = document.createElement("div");
  box.className = "node" + (node === root ? " root" : node.item.depth === 1 ? " level1" : "");
  box.dataset.color = node.color;
  const button = document.createElement("button");
  button.className = "label";
  button.title = label(node);
  button.dataset.id = node.id;
  const text = document.createElement("span");
  text.textContent = label(node);
  button.append(text);
  if (node === current) button.setAttribute("aria-current", "true");
  button.onclick = () => navigate(node);
  // A mouse press must not move its target out from under the pointer before click.
  box.addEventListener("focusin", event => {
    if (!event.target.matches(":active")) reveal(node);
  });
  box.append(button);
  if (node.children.length) {
    const toggle = document.createElement("button");
    toggle.className = "toggle";
    const folded = collapsed.has(node.id);
    toggle.textContent = folded ? "+" : "−";
    toggle.title = (folded ? "展开 " : "折叠 ") + label(node);
    toggle.setAttribute("aria-label", toggle.title);
    toggle.setAttribute("aria-expanded", String(!folded));
    toggle.onclick = () => {
      if (folded) collapsed.delete(node.id);
      else {
        for (let p = current.parent; p; p = p.parent) {
          if (p === node) { select(node); break; }
        }
        collapsed.add(node.id);
      }
      layout(node);
    };
    box.append(toggle);
  }
  node.box = box;
  node.button = button;
  return box;
}

// A bottom-up pass assigns each visible branch its vertical space. A top-down
// pass centers parents, using measured labels so CJK and Latin text can mix.
function layout(anchor) {
  const previous = anchor && { x: anchor.x, y: anchor.y };
  const visible = [root];
  const fragment = document.createDocumentFragment();
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("aria-hidden", "true");
  fragment.append(svg);
  for (const node of visible) {
    fragment.append(makeNode(node));
    if (!collapsed.has(node.id)) {
      for (const child of node.children) visible.push(child);
    }
  }
  tree.replaceChildren(fragment);
  for (const node of visible) {
    node.w = node.box.offsetWidth;
    node.h = node.box.offsetHeight;
    node.span = 0;
  }
  for (let i = visible.length - 1; i >= 0; --i) {
    const node = visible[i];
    node.span = Math.max(node.span, node.h);
    const p = node.parent;
    if (p) p.span += (p.span ? (p === root ? 20 : 10) : 0) + node.span;
  }
  root.x = root.top = 0;
  width = 0;
  height = root.span;
  for (const node of visible) {
    const p = node.parent;
    if (p) {
      node.x = p.x + p.w + (p === root ? 60 : 44);
      node.top = p.next;
      p.next += node.span + (p === root ? 20 : 10);
    }
    node.next = node.top;
    node.y = node.top + node.span / 2;
    node.box.style.left = node.x + "px";
    node.box.style.top = (node.y - node.h / 2) + "px";
    width = Math.max(width, node.x + node.w);
    if (p) {
      const path = document.createElementNS(svg.namespaceURI, "path");
      const start = p.x + p.w - 2, mid = (start + node.x) / 2;
      path.dataset.color = node.color;
      path.setAttribute("d", "M" + start + " " + p.y + " C" + mid + " " + p.y + " " + mid + " " + node.y + " " + node.x + " " + node.y);
      svg.append(path);
    }
  }
  if (view.fit || !previous) fit(false);
  else {
    view.x += (previous.x - anchor.x) * view.scale;
    view.y += (previous.y - anchor.y) * view.scale;
    transform();
  }
}

function select(node, { remember = true, rebuild = false, edited = false } = {}) {
  const last = current;
  if (remember && last && last !== node && nodes.has(last.id)) {
    trail.push({ id: last.id, scroll: main.scrollTop });
    if (trail.length > 100) trail.shift();
  }
  current = node;
  for (let p = node.parent; p; p = p.parent) {
    if (collapsed.delete(p.id)) rebuild = true;
  }
  if (rebuild) layout(last && nodes.has(last.id) ? last : null);
  last?.button.removeAttribute("aria-current");
  node.button.setAttribute("aria-current", "true");
  reveal(node);
  showPath();
  if (last !== node || edited) showNote(last !== node);
}

// Only explicit navigation goes back to the editor. Serialize requests so a
// slower click cannot arrive after a newer one, and skip intermediate clicks.
let queued, sending = false;
syncEditor.onchange = () => {
  if (!syncEditor.checked) queued = undefined;
};
async function navigate(node, options) {
  select(node, options);
  if (!syncEditor.checked) return;
  queued = node.id;
  if (sending) return;
  sending = true;
  try {
    while (queued !== undefined) {
      const id = queued;
      queued = undefined;
      const response = await fetch("select/" + id, {
        method: "POST", mode: "same-origin", referrerPolicy: "same-origin",
        headers: { "X-LeoNSH-Map": "select" },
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

back.onclick = () => {
  const entry = trail.pop();
  navigate(nodes.get(entry.id), { remember: false });
  main.scrollTop = entry.scroll;
};
main.addEventListener("click", event => {
  const link = event.target.closest('a[href^="#leo-section-"]');
  if (!link) return;
  event.preventDefault();
  const target = nodes.get(Number(link.hash.slice("#leo-section-".length)));
  if (target) navigate(target);
});

function update({ order, changed, selected }) {
  let restructure = !!order;
  let rebuild = !!order;
  for (const item of changed) {
    const node = nodes.get(item.id) || { id: item.id };
    if (node.item?.depth !== item.depth) restructure = true;
    if (node.item?.title !== item.title) rebuild = true;
    node.item = item;
    nodes.set(item.id, node);
  }
  if (order) {
    sequence = order;
    const ids = new Set(order);
    for (const id of nodes.keys()) {
      if (!ids.has(id)) { nodes.delete(id); collapsed.delete(id); }
    }
    for (let i = trail.length - 1; i >= 0; --i) {
      if (!ids.has(trail[i].id)) trail.splice(i, 1);
    }
  }
  // Reparenting a node can change only its depth, without changing the order.
  if (restructure) {
    rebuild = true;
    root = nodes.get(sequence[0]);
    const ancestors = [];
    for (const id of sequence) {
      const node = nodes.get(id);
      const depth = node.item.depth;
      node.children = [];
      node.parent = ancestors[depth - 1];
      node.color = depth === 1 ? node.parent.children.length % 5 : node.parent?.color || 0;
      node.parent?.children.push(node);
      ancestors[depth] = node;
      if (!current && sequence.length > 60 && depth === 2) collapsed.add(id);
    }
  }
  if (rebuild) {
    byId("name").textContent = label(root);
    document.title = label(root) + " · 思维导图 · LeoNSH";
  }
  // Apply editor updates without echoing them back as another click.
  const follow = selected != null && (editorSelection !== selected || changed.some(s => s.id === selected));
  editorSelection = selected;
  const node = (follow && nodes.get(selected)) || nodes.get(current?.id) || root;
  const edited = changed.some(s => s.id === node.id);
  if (rebuild || node !== current || edited) select(node, { remember: false, rebuild, edited });
}

byId("fit").onclick = () => fit();
byId("in").onclick = () => zoom(view.scale * 1.2);
byId("out").onclick = () => zoom(view.scale / 1.2);
byId("zoom").onclick = () => zoom(1);
byId("locate").onclick = () => {
  if (!current) return;
  view.fit = false;
  reveal(current, true);
};
canvas.addEventListener("wheel", event => {
  event.preventDefault();
  const rect = canvas.getBoundingClientRect();
  zoom(view.scale * Math.exp(-event.deltaY * .0015), event.clientX - rect.left, event.clientY - rect.top);
}, { passive: false });
canvas.onpointerdown = event => {
  if (event.button || event.target.closest("button")) return;
  canvas.setPointerCapture(event.pointerId);
  const x = event.clientX - view.x, y = event.clientY - view.y;
  canvas.onpointermove = move => {
    view.fit = false;
    view.x = move.clientX - x;
    view.y = move.clientY - y;
    transform();
  };
};
canvas.onlostpointercapture = () => { canvas.onpointermove = null; };

const splitter = byId("splitter");
function resize(percent) {
  const size = clamp(percent, 30, 72);
  byId("split").style.setProperty("--map-size", size + "%");
  splitter.setAttribute("aria-valuenow", Math.round(size));
}
splitter.onpointerdown = event => {
  splitter.setPointerCapture(event.pointerId);
  splitter.onpointermove = move => resize(move.clientX * 100 / innerWidth);
};
splitter.onlostpointercapture = () => { splitter.onpointermove = null; };
splitter.onkeydown = event => {
  if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
    event.preventDefault();
    resize(canvas.clientWidth * 100 / innerWidth + (event.key === "ArrowRight" ? 2 : -2));
  }
};
new ResizeObserver(() => {
  if (current) view.fit ? fit(false) : reveal(current);
}).observe(canvas);

startPreview(update, () => {
  if (current && main.querySelector(".diagram, .diagram-source")) keepPosition(() => showNote(true));
});
