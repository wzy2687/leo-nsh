"use strict";
const nav = document.querySelector("nav");
const nodes = new Map();
let active;
let selectedId;
let lastScrollY = window.scrollY;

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

// Only direct clicks select an outline occurrence. Leave scrolling, text
// selection, Markdown links (including footnotes) and form controls alone.
function selectFromPage(event) {
  if (!syncEditor.checked || event.defaultPrevented || event.button !== 0 ||
      event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
  const inNav = event.currentTarget === nav;
  if (!inNav && (event.target.closest("a, button, input, label, select, textarea, summary") ||
      !window.getSelection().isCollapsed)) return;
  const id = inNav ? event.target.closest("a")?.hash.slice(1) : event.target.closest("main > section")?.id;
  const node = nodes.get(id);
  if (!node) return;
  if (!inNav) {
    // Do not scroll a partly visible paragraph when the editor echoes this click.
    selectedId = node.item.id;
    highlight(node.section);
  }
  sendSelection(node.item.id);
}
nav.addEventListener("click", selectFromPage);
main.addEventListener("click", selectFromPage);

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
startPreview(update, () => keepPosition(() => {
  for (const { section, item } of nodes.values()) {
    if (section.querySelector(".diagram, .diagram-source")) renderBody(section.lastElementChild, item);
  }
}));
