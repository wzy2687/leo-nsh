import { computed, signal, Storage, type Point, type Size } from "nsh";
import { decodeLayout, encodeLayout, type FloatingPanel } from "./editorLayout";
import type { DockAreaLayout, DockNode, EditorSelection } from "nsh/base";
import type { LeoStore } from "./store";
import type { WorkspaceStateDto } from "./types";

const MAX_BODY_TABS = 12;

interface TabInfo {
  id: string;
  gnx: string;
  label: string;
  dirty: boolean;
}

interface BodyView {
  text: string;
  language: string;
  tabWidth: number;
  wrap: boolean;
}

export interface BodySession {
  tab: BodyTab;
  text: string;
}

export class BodyTab {
  readonly session = signal<BodySession | null>(null);
  readonly lastEdit = signal(0);
  readonly language = signal<string | null>(null);
  readonly wrap = signal(false);
  readonly tabWidth = signal(-4);
  readonly label = signal("");
  readonly dirty = signal(false);
  readonly index = signal(0);
  selections?: EditorSelection[];
  id = "";

  constructor(readonly key: string, readonly gnx: string) {}

  update(info: TabInfo) {
    this.id = info.id;
    this.label.set(info.label);
    this.dirty.set(info.dirty);
  }

  show(view: BodyView | null, reset = false) {
    if (!view) {
      this.session.set(null);
      return;
    }
    this.language.set(view.language === "plain" ? null : view.language);
    this.tabWidth.set(view.tabWidth);
    this.wrap.set(view.wrap);
    if (reset || this.session()?.text !== view.text) this.session.set({ tab: this, text: view.text });
  }
}

type Group = Extract<DockNode, { type: "tabs" }>;
interface LayoutCache {
  path: string | null;
  key: string;
  last: string;
  loading: boolean;
}
interface Layout {
  dock: DockAreaLayout;
  tabs: Map<string, BodyTab>;
  active: string;
  floating: FloatingPanel[];
  cache?: LayoutCache;
}

function groups(node: DockNode): Group[] {
  return node.type === "tabs" ? [node] : node.children.flatMap(groups);
}

const current = (group: Group) => group.panels[group.activeIndex ?? 0];
const groupOf = (layout: Layout, key: string) => groups(layout.dock.center).find((g) => g.panels.includes(key));

function row(panels: string[], activeIndex = 0): DockAreaLayout {
  return { center: { type: "split", axis: "horizontal", children: [{ type: "tabs", panels, activeIndex }] } };
}

// Remove a closed or detached panel, keeping the sizes of unaffected siblings.
function prune(node: DockNode, keep: (key: string) => boolean, root = false): DockNode | null {
  if (node.type === "tabs") {
    const panels = node.panels.filter(keep);
    if (!panels.length) return null;
    const index = panels.indexOf(current(node));
    return { ...node, panels, activeIndex: index >= 0 ? index : Math.min(node.activeIndex ?? 0, panels.length - 1) };
  }
  const children: DockNode[] = [];
  const sizes: (number | null)[] = [];
  node.children.forEach((child, i) => {
    const kept = prune(child, keep);
    if (kept) {
      children.push(kept);
      sizes.push(node.sizes?.[i] ?? null);
    }
  });
  if (!children.length) return null;
  if (children.length === 1 && !root) return children[0];
  return { ...node, children, sizes };
}

/** DockArea handles the drag and resize gestures. Each outline owns its layout,
 * and only visible nodes need an editor session and a copy of their body. */
export class BodyTabs {
  readonly dock = signal<DockAreaLayout>(row([]));
  readonly active = signal("");
  readonly groupCount = computed(() => groups(this.dock().center).length);
  readonly split = computed(() => this.groupCount() > 1);
  readonly floating = signal<FloatingPanel[]>([]);
  private resizeTimer?: ReturnType<typeof setTimeout>;
  private writes = new Set<Promise<void>>();
  private layouts = new Map<number, Layout>();
  private layout?: Layout;
  private serial = 0;

  constructor(private store: LeoStore) {}

  panel(key: string) {
    return this.layout?.tabs.get(key);
  }

  private add(layout: Layout, gnx: string) {
    const tab = new BodyTab("node-" + ++this.serial, gnx);
    layout.tabs.set(tab.key, tab);
    return tab;
  }

  private remove(layout: Layout, keep: (key: string) => boolean) {
    const center = prune(layout.dock.center, keep, true);
    layout.dock = center ? { center } : row([]);
  }

  private visit(layout: Layout, tab: BodyTab) {
    // Map order is least to most recently visited. encodeLayout preserves that
    // order separately from the visual order in each dock group.
    layout.tabs.delete(tab.key);
    layout.tabs.set(tab.key, tab);
    if (layout.tabs.size <= MAX_BODY_TABS) return;

    // Old layouts can be over the limit by more than one. Even with a
    // floating editor active, the main window needs one docked editor.
    const docked = new Set(groups(layout.dock.center).flatMap((g) => g.panels));
    for (const key of layout.tabs.keys()) {
      if (layout.tabs.size <= MAX_BODY_TABS) break;
      if (key === tab.key || (docked.size === 1 && docked.has(key))) continue;
      docked.delete(key);
      layout.tabs.delete(key);
    }
    this.remove(layout, (key) => layout.tabs.has(key));
    layout.floating = layout.floating.filter((panel) => layout.tabs.has(panel.key));
  }

  private track(layout: Layout, path: string | null) {
    if (!layout.cache || layout.cache.path !== path) {
      const full = this.store.engine.editorLayoutPath();
      const firstOpen = !layout.cache;
      const key = full ? "leonsh:editor-layout:v1:" + full : "";
      const cache = { path, key, last: "", loading: firstOpen && !!key };
      layout.cache = cache;
      if (cache.loading) {
        cache.last = encodeLayout(layout);
        void this.load(layout, cache);
        return;
      }
      // Save As keeps the layout in memory and starts a separate history at the new path.
    }
    this.remember(layout);
  }

  private async load(layout: Layout, cache: LayoutCache) {
    const raw = await Storage.getItem(cache.key).catch(() => null);
    if (!cache.loading || layout.cache !== cache) return;
    cache.loading = false;
    if (layout !== this.layout) {
      // If the user switched away during the read, retry on first display.
      layout.cache = undefined;
      return;
    }
    if (!raw) return;
    const restored: Layout = { dock: row([]), tabs: new Map(), active: "", floating: [], cache };
    try {
      Object.assign(restored, decodeLayout(raw, (gnx, id) => {
        const tab = this.add(restored, gnx);
        tab.id = id;
        return tab.key;
      }));
    } catch {
      return; // A damaged local preference must never prevent opening the outline.
    }
    this.resolve(restored);
    if (!restored.tabs.size) return;
    const first = groups(restored.dock.center)[0];
    if (!first.panels.length) first.panels.push(restored.floating.shift()!.key);
    const key = restored.tabs.has(restored.active) ? restored.active : current(first);
    const tab = restored.tabs.get(key)!;
    const file = this.store.state().activeFileId;
    if (file === null || !this.store.engine.selectBodyTab(tab.id, tab.gnx)) return;
    restored.active = key;
    this.layouts.set(file, restored);
    cache.last = encodeLayout(restored);
    this.store.refresh(true);
  }

  private remember(layout: Layout) {
    const cache = layout.cache;
    if (!cache?.key) return;
    const text = encodeLayout(layout);
    if (text === cache.last) return;
    cache.loading = false; // A late read must not replace tabs the user has just opened.
    cache.last = text;
    const write = Storage.setItem(cache.key, text).catch(() => {
      if (cache.last === text) cache.last = "";
    });
    this.writes.add(write);
    void write.then(() => this.writes.delete(write));
  }

  private resized(layout: Layout) {
    if (!layout.cache?.key) return;
    if (this.resizeTimer) clearTimeout(this.resizeTimer);
    this.resizeTimer = setTimeout(() => {
      this.resizeTimer = undefined;
      this.remember(layout);
    }, 200);
  }

  windowBounds(key: string, position: Point, size: Size) {
    const layout = this.layout;
    const panel = layout?.floating.find((f) => f.key === key);
    if (!layout || !panel) return;
    panel.position = position;
    panel.size = size;
    this.resized(layout);
  }

  async flush() {
    if (this.resizeTimer) {
      clearTimeout(this.resizeTimer);
      this.resizeTimer = undefined;
      if (this.layout) this.remember(this.layout);
    }
    await Promise.all(this.writes);
  }

  private resolve(layout: Layout) {
    const tabs = [...layout.tabs.values()];
    if (!tabs.length) return;
    const positions = tabs.map((t) => [t.id, t.gnx]);
    const info: TabInfo[] = JSON.parse(this.store.engine.bodyTabsJson(JSON.stringify(positions)));
    const byGnx = new Map(info.map((t) => [t.gnx, t]));
    for (const tab of tabs) {
      const updated = byGnx.get(tab.gnx);
      if (updated) tab.update(updated);
      else layout.tabs.delete(tab.key);
    }
    if (tabs.length !== layout.tabs.size) {
      this.remove(layout, (k) => layout.tabs.has(k));
      layout.floating = layout.floating.filter((f) => layout.tabs.has(f.key));
    }
  }

  private select(layout: Layout, state: WorkspaceStateDto) {
    const gnx = state.selectedGnx;
    const previous = layout.tabs.get(layout.active);
    const target = groupOf(layout, layout.active) ?? groups(layout.dock.center)[0];
    let tab = previous?.gnx === gnx ? previous : [...layout.tabs.values()].find((t) => t.gnx === gnx);
    if (!tab) {
      tab = this.add(layout, gnx);
      // The second view created by splitting a single tab follows the next selection.
      const replace = previous && target.panels.includes(previous.key) &&
        [...layout.tabs.values()].some((t) => t !== previous && t.gnx === previous.gnx);
      if (replace) {
        target.panels.splice(target.panels.indexOf(previous.key), 1, tab.key);
        layout.tabs.delete(previous.key);
      } else {
        target.panels.push(tab.key);
      }
      layout.dock = { ...layout.dock };
    }
    const group = groupOf(layout, tab.key);
    if (group && current(group) !== tab.key) {
      group.activeIndex = group.panels.indexOf(tab.key);
      layout.dock = { ...layout.dock };
    }
    layout.active = tab.key;
    this.visit(layout, tab);
  }

  sync(state: WorkspaceStateDto, { typing = false, reset = false } = {}) {
    const file = state.activeFileId;
    if (!typing) {
      if (this.layout && (file === null || this.layouts.get(file) !== this.layout)) void this.flush();
      for (const id of this.layouts.keys()) {
        if (!state.files.some((f) => f.id === id)) this.layouts.delete(id);
      }
    }
    if (file === null || !state.selectedId || !state.selectedGnx) {
      this.layout = undefined;
      this.active.set("");
      this.floating.set([]);
      this.dock.set(row([]));
      return;
    }
    const layout: Layout = this.layouts.get(file) ?? { active: "", dock: row([]), tabs: new Map(), floating: [] };
    this.layouts.set(file, layout);
    this.layout = layout;
    if (typing && layout.cache?.loading) layout.cache.loading = false;
    if (!typing) {
      this.resolve(layout);
      this.select(layout, state);
    }
    const visible = new Set(layout.floating.map((f) => f.key));
    groups(layout.dock.center).forEach((group, i) => {
      visible.add(current(group));
      for (const key of group.panels) layout.tabs.get(key)?.index.set(i);
    });
    for (const tab of layout.tabs.values()) {
      const same = tab.gnx === state.selectedGnx;
      if (same) tab.update({
        id: state.selectedId, gnx: state.selectedGnx, label: state.selectedHeadline, dirty: state.selectedIsDirty,
      });
      if (!visible.has(tab.key)) {
        tab.show(null);
        continue;
      }
      if (typing && !same && !tab.id.startsWith(state.selectedId + "/") && !state.selectedHeadline.startsWith("@")) continue;
      tab.show(same ? {
        text: state.selectedBody, language: state.selectedLanguage, tabWidth: state.selectedTabWidth, wrap: state.selectedWrap,
      } : JSON.parse(this.store.engine.bodyViewJson(tab.id, tab.gnx)), reset && same);
    }
    this.active.set(layout.active);
    this.dock.set(layout.dock);
    this.floating.set(layout.floating);
    if (!typing) this.track(layout, state.filePath);
  }

  activate(key: string, focus = true) {
    this.store.takeRename();
    const layout = this.layout;
    const tab = layout?.tabs.get(key);
    if (!layout || !tab) return false;
    if (!this.store.engine.selectBodyTab(tab.id, tab.gnx)) {
      this.store.refresh();
      return false;
    }
    layout.active = key;
    this.store.refresh();
    if (focus) this.store.bodyFocusRequests.update((n) => n + 1);
    return true;
  }

  rearrange(dock: DockAreaLayout) {
    const layout = this.layout;
    if (!layout) return;
    const old = groups(layout.dock.center);
    const next = groups(dock.center);
    const keys = next.flatMap((g) => g.panels);
    // Ignore late reports from an outline that has already been switched or closed.
    const owners = new Map(old.flatMap((g) => g.panels.map((key) => [key, g] as const)));
    if (keys.length !== owners.size || keys.some((k) => !owners.has(k))) return;
    // A move may expose another tab in the source group. Prefer the destination.
    // Until the first native report, programmatically added groups have no id.
    const moved = next.find((g) => {
      const from = owners.get(current(g))!;
      if (from.id !== undefined) return from.id !== g.id;
      return g.panels.some((k) => owners.get(k) !== from) ||
        (next.length > old.length && g.panels.length === 1 && from.panels.length > 1 && current(g) === layout.active);
    });
    const target = moved ?? next.find((g) => current(owners.get(current(g))!) !== current(g));
    layout.dock = dock;
    if (target) this.activate(current(target));
    else if (old.length !== next.length) this.store.refresh();
    else {
      this.dock.set(dock);
      this.resized(layout);
    }
  }

  close(key: string, others = false) {
    const layout = this.layout;
    if (!layout) return;
    const group = groupOf(layout, key);
    if (!group) return;
    const remove = others ? group.panels.filter((k) => k !== key) : [key];
    if (groups(layout.dock.center).flatMap((g) => g.panels).length <= remove.length) return;
    const neighbor = group.panels[Math.max(0, group.panels.indexOf(key) - 1)];
    this.remove(layout, (k) => !remove.includes(k));
    for (const k of remove) layout.tabs.delete(k);
    const fallback = layout.tabs.has(neighbor) ? neighbor : current(groups(layout.dock.center)[0]);
    this.activate(others ? key : layout.tabs.has(layout.active) ? layout.active : fallback);
  }

  move(key: string, direction: number) {
    const layout = this.layout;
    if (!layout) return;
    const list = groups(layout.dock.center);
    const group = groupOf(layout, key);
    if (!group) return;
    const target = list[list.indexOf(group) + direction];
    if (!target) return;
    const selected = current(group);
    group.panels.splice(group.panels.indexOf(key), 1);
    if (selected !== key) group.activeIndex = group.panels.indexOf(selected);
    target.panels.push(key);
    this.remove(layout, () => true);
    this.activate(key);
  }

  splitAt(key: string, axis: "horizontal" | "vertical") {
    const layout = this.layout;
    const tab = layout?.tabs.get(key);
    if (!layout || !tab) return;
    const source = groupOf(layout, key);
    if (!source) return;
    if (source.panels.length > 1) {
      const i = source.panels.indexOf(key);
      const previous = current(source);
      source.panels.splice(i, 1);
      source.activeIndex = previous === key ? Math.max(0, i - 1) : source.panels.indexOf(previous);
    } else {
      const copy = this.add(layout, tab.gnx);
      copy.selections = tab.selections;
      key = copy.key;
    }
    const panel = key;
    const divide = (node: DockNode): DockNode => {
      if (node === source) return { type: "split", axis, children: [node, { type: "tabs", panels: [panel] }] };
      return node.type === "tabs" ? node : { ...node, children: node.children.map(divide) };
    };
    layout.dock = { center: divide(layout.dock.center) };
    this.activate(key);
  }

  toggleSplit() {
    const layout = this.layout;
    if (!layout) return;
    const list = groups(layout.dock.center);
    const active = groupOf(layout, layout.active) ? layout.active : current(list[0]);
    if (list.length === 1) return this.splitAt(active, "horizontal");
    const seen = new Set<string>();
    const keys = list.flatMap((g) => g.panels).filter((key) => {
      const tab = layout.tabs.get(key)!;
      if (seen.has(tab.gnx) || (key !== active && tab.gnx === layout.tabs.get(active)?.gnx)) {
        layout.tabs.delete(key);
        return false;
      }
      seen.add(tab.gnx);
      return true;
    });
    layout.dock = row(keys, keys.indexOf(active));
    this.activate(active);
  }

  detach(key: string, position?: Point) {
    const layout = this.layout;
    if (!layout || !groupOf(layout, key)) return;
    if (groups(layout.dock.center).flatMap((g) => g.panels).length < 2) return;
    this.remove(layout, (k) => k !== key);
    layout.floating = [...layout.floating, { key, position }];
    this.activate(key);
  }

  restore(key: string) {
    const layout = this.layout;
    if (!layout?.floating.some((f) => f.key === key)) return;
    layout.floating = layout.floating.filter((f) => f.key !== key);
    const target = groupOf(layout, layout.active) ?? groups(layout.dock.center)[0];
    target.panels.push(key);
    layout.dock = { ...layout.dock };
    this.activate(key);
  }
}
