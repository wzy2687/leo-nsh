"use strict";
const main = document.querySelector("main");
const nav = document.querySelector("nav");
const statusText = document.querySelector("#status");
const nodes = new Map();
let active;

function currentSection() {
  let current = main.firstElementChild;
  while (current?.nextElementSibling?.getBoundingClientRect().top <= 85) {
    current = current.nextElementSibling;
  }
  return current;
}

function highlight() {
  const link = nodes.get(currentSection()?.id)?.link;
  if (link === active) return;
  active?.removeAttribute("aria-current");
  active = link;
  active?.setAttribute("aria-current", "location");
  if (active && (active.offsetTop < nav.scrollTop || active.offsetTop + active.offsetHeight > nav.scrollTop + nav.clientHeight)) {
    nav.scrollTop = active.offsetTop - nav.clientHeight / 2;
  }
}

// Keep the actual elements, including selections and horizontal scroll in other sections.
function arrange(parent, children) {
  let next = parent.firstElementChild;
  for (const child of children) {
    if (next !== child) parent.insertBefore(child, next);
    else next = next.nextElementSibling;
  }
}

function update({ order, changed }) {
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
  for (const { id, title, html, depth } of changed) {
    const key = String(id);
    if (!nodes.has(key)) {
      const section = document.createElement("section");
      section.id = key;
      const link = document.createElement("a");
      link.href = "#" + key;
      nodes.set(key, { section, link });
    }
    const { section, link } = nodes.get(key);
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
    // Only the safe GFM renderer produces html. Headlines always use textContent.
    body.innerHTML = html;
    for (const a of body.querySelectorAll("a")) {
      const href = a.getAttribute("href") || "";
      if (/^https?:\/\//i.test(href)) {
        a.target = "_blank";
        a.rel = "noopener noreferrer";
      } else if (!href.startsWith("#") && !/^mailto:/i.test(href)) {
        a.removeAttribute("href");
      }
    }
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
  highlight();
}

window.addEventListener("scroll", highlight, { passive: true });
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
