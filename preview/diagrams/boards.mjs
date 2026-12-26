import { Graph, Point } from "@maxgraph/core";
import { parseDrawIOFile } from "@open-pencil/drawio";
import { specification } from "./common.mjs";

const palette = ["#d95154", "#dd8235", "#b79524", "#2d9967", "#3176c5", "#9557c5"];
const color = s => /^#[0-9a-f]{3,8}$/i.test(s) || /^[a-z]{3,20}$/i.test(s) ? s : undefined;
const point = p => p ? new Point(p.x, p.y) : null;

function canvas(graph, source, ink) {
  const { nodes, edges = [] } = specification(source);
  if (!nodes?.length || nodes.length + edges.length > 1000) throw Error("请检查画布节点数量");
  const parent = graph.getDefaultParent();
  const map = new Map();
  for (const n of nodes) {
    if (![n.x, n.y, n.width, n.height].every(Number.isFinite) || !n.id) throw Error("缺少节点坐标或尺寸");
    const stroke = palette[Number(n.color) - 1] || color(n.color) || ink;
    const label = n.text ?? n.label ?? n.file ?? n.url ?? "";
    const group = n.type === "group";
    const cell = graph.insertVertex(parent, null, String(label), n.x, n.y, n.width, n.height, {
      rounded: true, arcSize: 10, dashed: group, whiteSpace: "wrap", fontSize: 15,
      fillColor: group ? "none" : stroke, fillOpacity: 9, strokeColor: stroke,
      fontColor: ink, verticalAlign: group ? "top" : "middle", spacing: 8,
    });
    map.set(n.id, cell);
  }
  const sides = { top: [.5, 0], bottom: [.5, 1], left: [0, .5], right: [1, .5] };
  for (const edge of edges) {
    const from = map.get(edge.fromNode), to = map.get(edge.toNode);
    if (!from || !to) throw Error("连线找不到对应的节点");
    const style = {
      strokeColor: palette[Number(edge.color) - 1] || color(edge.color) || ink,
      fontColor: ink, fontSize: 13, startArrow: edge.fromEnd === "arrow" ? "block" : "none",
      endArrow: edge.toEnd === "none" ? "none" : "block",
    };
    for (const [side, key] of [[edge.fromSide, "exit"], [edge.toSide, "entry"]]) {
      if (Object.hasOwn(sides, side)) [style[key + "X"], style[key + "Y"]] = sides[side];
    }
    const line = graph.insertEdge(parent, null, String(edge.label || ""), from, to, style);
    if (edge.label) line.geometry.offset = new Point(0, -12);
  }
}

// Translate a constrained set of draw.io styles into maxGraph styles. Keep labels plain.
function cellStyle({ names, values }, ink) {
  const style = { strokeColor: ink, fontColor: ink, fillColor: "none" };
  const shape = values.shape || names[0];
  if (["rectangle", "ellipse", "rhombus", "triangle", "hexagon", "cylinder", "cloud", "swimlane", "actor"].includes(shape)) {
    style.shape = shape;
    if (["ellipse", "rhombus", "triangle", "hexagon"].includes(shape)) style.perimeter = shape + "Perimeter";
  }
  if (shape === "text" || shape === "group") style.strokeColor = "none";
  for (const key of ["strokeColor", "fillColor", "fontColor", "gradientColor", "labelBackgroundColor"]) {
    if (color(values[key])) style[key] = values[key];
  }
  for (const key of ["rounded", "dashed", "shadow", "curved", "startFill", "endFill"]) {
    if (key in values) style[key] = values[key] === "1";
  }
  for (const key of ["strokeWidth", "fontSize", "fontStyle", "opacity", "rotation", "exitX", "exitY", "entryX", "entryY"]) {
    if (Number.isFinite(Number(values[key]))) style[key] = Number(values[key]);
  }
  for (const key of ["edgeStyle", "endArrow", "startArrow", "whiteSpace", "align", "verticalAlign"]) {
    if (/^[a-zA-Z]+$/.test(values[key] || "")) style[key] = values[key];
  }
  return style;
}

function drawio(graph, source, ink) {
  const file = parseDrawIOFile(source, { remaining: 2_000_000 });
  const page = file?.pages[0];
  if (!page?.cells.length || page.cells.length > 1000) throw Error("请检查 draw.io 的 XML 和节点数量");
  const hidden = new Set(page.layers.filter(l => !l.visible).map(l => l.id));
  const map = new Map();
  for (const item of [...page.cells].sort((a, b) => (a.kind === "edge") - (b.kind === "edge"))) {
    if (!item.visible || hidden.has(item.parent)) {
      hidden.add(item.id);
      continue;
    }
    const parent = map.get(item.parent) || graph.getDefaultParent();
    const style = cellStyle(item.style, ink);
    const label = item.style.values.html === "1"
      ? item.value.replace(/<br\s*\/?>/gi, "\n").replace(/<[^>]*>/g, "").replace(/&nbsp;/g, " ")
      : item.value;
    const g = item.geometry;
    const cell = item.kind === "edge"
      ? graph.insertEdge(parent, null, label, map.get(item.source), map.get(item.target), style)
      : graph.insertVertex(parent, null, label, g.x, g.y, g.width, g.height, style, g.relative);
    if (g.points.length) cell.geometry.points = g.points.map(point);
    cell.geometry.sourcePoint = point(g.sourcePoint);
    cell.geometry.targetPoint = point(g.targetPoint);
    cell.geometry.offset = point(g.offset);
    if (item.kind === "edge" && label && !g.offset) cell.geometry.offset = new Point(0, -12);
    map.set(item.id, cell);
  }
}

export function render({ kind, source, dark }) {
  const container = document.createElement("div");
  const graph = new Graph(container, undefined, []);
  graph.setEnabled(false);
  const ink = dark ? "#e0e7ef" : "#27364b";
  try {
    graph.batchUpdate(() => (kind === "drawio" ? drawio : canvas)(graph, source, ink));
    const { x, y, width, height } = graph.getGraphBounds();
    if (!width || !height || width > 32000 || height > 32000) throw Error("画布尺寸无效");
    const svg = container.querySelector("svg");
    svg.removeAttribute("style");
    svg.setAttribute("viewBox", [x - 14, y - 14, width + 28, height + 28].join(" "));
    svg.setAttribute("width", width + 28);
    svg.setAttribute("height", height + 28);
    return new XMLSerializer().serializeToString(svg);
  } finally {
    graph.destroy();
  }
}
