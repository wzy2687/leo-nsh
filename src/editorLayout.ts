import type { Point, Size } from "nsh";
import type { DockNode } from "nsh/base";

export interface FloatingPanel {
  key: string;
  position?: Point;
  size?: Size;
}

interface SavedLayout {
  center: DockNode;
  active: string;
  tabs: { key: string; gnx: string; id: string }[];
  floating: FloatingPanel[];
}

// Only store the identities and geometry. In particular, a BodyTab holds an
// editor session which can contain unsaved text and must never be serialized.
export function encodeLayout(layout: {
  dock: { center: DockNode };
  active: string;
  tabs: Map<string, { key: string; gnx: string; id: string }>;
  floating: FloatingPanel[];
}) {
  const data: SavedLayout = {
    center: layout.dock.center,
    active: layout.active,
    tabs: [...layout.tabs.values()].map(({ key, gnx, id }) => ({ key, gnx, id })),
    floating: layout.floating,
  };
  return JSON.stringify(data);
}

/** Rebuild NSH's tree with fresh panel keys. Cached group IDs belong to the old
 * DockArea, and window IDs must be unique across all outlines in this process. */
export function decodeLayout(raw: string, add: (gnx: string, id: string) => string) {
  const data = JSON.parse(raw) as SavedLayout;
  const keys = new Map<string, string>();
  for (const { key, gnx, id } of data.tabs) {
    if (typeof key !== "string" || keys.has(key) || typeof gnx !== "string" || !gnx ||
        typeof id !== "string" || !/^\d+(\/\d+)*$/.test(id)) throw new Error("Invalid editor tab");
    keys.set(key, add(gnx, id));
  }
  const active = keys.get(data.active);
  const take = (key: string) => {
    const panel = keys.get(key);
    if (!panel) throw new Error("Unknown or repeated editor panel");
    keys.delete(key);
    return panel;
  };
  function read(node: DockNode): DockNode {
    if (node.type === "tabs" && Array.isArray(node.panels) && node.panels.length) {
      const activeIndex = node.activeIndex ?? 0;
      if (!Number.isInteger(activeIndex) || activeIndex < 0 || activeIndex >= node.panels.length) {
        throw new Error("Invalid active tab");
      }
      return { type: "tabs", panels: node.panels.map(take), activeIndex };
    }
    if (node.type !== "split" || !["horizontal", "vertical"].includes(node.axis) ||
        !Array.isArray(node.children) || !node.children.length) throw new Error("Invalid editor split");
    const sizes = node.children.map((_, i) => {
      const size = node.sizes?.[i];
      return typeof size === "number" && Number.isFinite(size) && size > 0 ? size : null;
    });
    return { type: "split", axis: node.axis, children: node.children.map(read), sizes };
  }
  const center = read(data.center);
  const floating = data.floating.map(({ key, position, size }) => ({
    key: take(key),
    position: position && Number.isFinite(position.x) && Number.isFinite(position.y) ? position : undefined,
    size: size && Number.isFinite(size.width) && Number.isFinite(size.height) && size.width > 0 && size.height > 0 ? size : undefined,
  }));
  if (center.type !== "split" || !active || keys.size) throw new Error("Incomplete editor layout");
  return { dock: { center }, active, floating };
}
