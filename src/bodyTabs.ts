import { signal } from "nsh";
import type { EditorSelection } from "nsh/base";
import type { LeoStore } from "./store";
import type { WorkspaceStateDto } from "./types";

export type Side = 0 | 1;

interface TabInfo {
  id: string;
  gnx: string;
  label: string;
  dirty: boolean;
}

export interface BodyTab extends TabInfo {
  selections?: EditorSelection[];
}

interface Group {
  tabs: BodyTab[];
  current: BodyTab;
}

interface Layout {
  groups: Group[];
  active: Side;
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

function pane() {
  return {
    tabs: signal<TabInfo[]>([]),
    session: signal<BodySession | null>(null),
    language: signal<string | null>(null),
    wrap: signal(false),
    tabWidth: signal(-4),
  };
}

/** Each outline owns its tabs. Only the two visible editors need a text session.
 * The outline remains the source of truth for edits, saves, clones and undo. */
export class BodyTabs {
  readonly panes = [pane(), pane()];
  readonly active = signal<Side>(0);
  readonly split = signal(false);
  private layouts = new Map<number, Layout>();
  private layout: Layout | undefined;

  constructor(private store: LeoStore) {}

  private show(side: Side, tab: BodyTab, view: BodyView, reset: boolean) {
    const p = this.panes[side];
    const prev = p.session();
    if (!view) {
      p.session.set(null);
      return;
    }
    p.language.set(view.language === "plain" ? null : view.language);
    p.tabWidth.set(view.tabWidth);
    p.wrap.set(view.wrap);
    if (reset || prev?.tab !== tab || prev.text !== view.text) p.session.set({ tab, text: view.text });
  }

  // Reconcile a structural change without fetching the text of every background tab.
  private resolve(layout: Layout) {
    const tabs = layout.groups.flatMap((g) => g.tabs);
    if (!tabs.length) return;
    const positions = tabs.map((t) => [t.id, t.gnx]);
    const info: TabInfo[] = JSON.parse(this.store.engine.bodyTabsJson(JSON.stringify(positions)));
    const byGnx = new Map(info.map((t) => [t.gnx, t]));
    for (const group of layout.groups) {
      const previous = group.tabs.indexOf(group.current);
      group.tabs = group.tabs.filter((tab) => {
        const updated = byGnx.get(tab.gnx);
        if (!updated) return false;
        Object.assign(tab, updated);
        return true;
      });
      if (group.tabs.length && !group.tabs.includes(group.current)) {
        group.current = group.tabs[Math.min(previous, group.tabs.length - 1)];
      }
    }
    layout.groups = layout.groups.filter((g) => g.tabs.length);
    if (layout.groups.length < 2) layout.active = 0;
  }

  sync(state: WorkspaceStateDto, { typing = false, reset = false } = {}) {
    if (!typing) {
      for (const id of this.layouts.keys()) {
        if (!state.files.some((f) => f.id === id)) this.layouts.delete(id);
      }
    }
    const file = state.activeFileId;
    if (file === null || !state.selectedId || !state.selectedGnx) {
      this.layout = undefined;
      this.active.set(0);
      this.split.set(false);
      for (const p of this.panes) {
        p.session.set(null);
        p.tabs.set([]);
      }
      return;
    }
    const layout: Layout = this.layouts.get(file) ?? { active: 0, groups: [] };
    this.layouts.set(file, layout);
    this.layout = layout;
    if (!typing) this.resolve(layout);
    const selected: TabInfo = {
      id: state.selectedId, gnx: state.selectedGnx, label: state.selectedHeadline, dirty: state.selectedIsDirty,
    };
    const groups = layout.groups;
    if (!groups.length) groups.push({ tabs: [selected], current: selected });
    const other = layout.active === 0 ? 1 : 0;
    if (groups[other]?.tabs.some((t) => t.gnx === selected.gnx) &&
        !groups[layout.active].tabs.some((t) => t.gnx === selected.gnx)) layout.active = other;
    const group = groups[layout.active];
    let tab = group.tabs.find((t) => t.gnx === selected.gnx);
    const dirtyChanged = tab?.dirty !== selected.dirty;
    if (!tab) {
      // Splitting a single tab initially shows the same node twice. The next
      // selection replaces that temporary duplicate in the focused pane.
      if (groups.length === 2 && groups[0].current.gnx === groups[1].current.gnx) group.tabs = [];
      tab = selected;
      group.tabs.push(tab);
    }
    Object.assign(tab, selected);
    group.current = tab;
    this.active.set(layout.active);
    this.split.set(groups.length === 2);
    for (const side of [0, 1] as const) {
      const g = groups[side];
      if (!g) {
        if (this.panes[side].tabs().length) this.panes[side].tabs.set([]);
        this.panes[side].session.set(null);
        continue;
      }
      const current = g.current;
      const same = current.gnx === selected.gnx;
      if (same) Object.assign(current, selected);
      if (!typing || dirtyChanged) {
        this.panes[side].tabs.set(g.tabs.map(({ id, gnx, label, dirty }) => ({ id, gnx, label, dirty })));
      }
      // Typing cannot change a sibling's body. An ancestor can still change
      // inherited directives, and @settings can affect the whole outline.
      if (typing && !same && !current.id.startsWith(selected.id + "/") && !selected.label.startsWith("@")) continue;
      this.show(side, current, same ? {
        text: state.selectedBody, language: state.selectedLanguage, tabWidth: state.selectedTabWidth, wrap: state.selectedWrap,
      } : JSON.parse(this.store.engine.bodyViewJson(current.id, current.gnx)), reset && same);
    }
  }

  activate(side: Side, gnx: string, focus = true) {
    this.store.takeRename();
    const layout = this.layout;
    const tab = layout?.groups[side]?.tabs.find((t) => t.gnx === gnx);
    if (!layout || !tab) return false;
    if (!this.store.engine.selectBodyTab(tab.id, tab.gnx)) {
      this.store.refresh();
      return false;
    }
    layout.active = side;
    layout.groups[side].current = tab;
    this.store.refresh();
    if (focus) this.store.bodyFocusRequests.update((n) => n + 1);
    return true;
  }

  keepOnly(side: Side, gnx: string) {
    if (!this.activate(side, gnx)) return;
    const group = this.layout!.groups[side];
    group.tabs = [group.current];
    this.store.refresh();
  }

  move(side: Side, gnx: string) {
    this.store.takeRename();
    const layout = this.layout;
    if (!layout) return;
    if (!layout.groups[1]) {
      if (this.activate(side, gnx, false)) this.toggleSplit();
      return;
    }
    const source = layout.groups[side];
    const target = side === 0 ? 1 : 0;
    const other = layout.groups[target];
    const tab = source.tabs.find((t) => t.gnx === gnx);
    if (!tab) return;
    if (!other.tabs.some((t) => t.gnx === gnx)) other.tabs.push(tab);
    this.remove(layout, side, tab);
    this.activate(layout.groups.length === 1 ? 0 : target, gnx);
  }

  private remove(layout: Layout, side: Side, tab: BodyTab) {
    const group = layout.groups[side];
    const index = group.tabs.indexOf(tab);
    group.tabs.splice(index, 1);
    if (!group.tabs.length) {
      layout.groups.splice(side, 1);
      layout.active = 0;
    } else if (group.current === tab) {
      group.current = group.tabs[Math.min(index, group.tabs.length - 1)];
    }
  }

  close(side: Side, gnx: string) {
    this.store.takeRename();
    const layout = this.layout;
    const group = layout?.groups[side];
    if (!layout || !group || (layout.groups.length === 1 && group.tabs.length === 1)) return;
    const tab = group.tabs.find((t) => t.gnx === gnx);
    if (!tab) return;
    this.remove(layout, side, tab);
    this.activate(layout.active, layout.groups[layout.active].current.gnx);
  }

  toggleSplit() {
    this.store.takeRename();
    const layout = this.layout;
    if (!layout) return;
    const [left, right] = layout.groups;
    const current = layout.groups[layout.active].current;
    if (right) {
      left.tabs.push(...right.tabs.filter((t) => !left.tabs.some((l) => l.gnx === t.gnx)));
      layout.groups = [left];
      this.activate(0, current.gnx);
    } else {
      const index = left.tabs.indexOf(current);
      if (left.tabs.length > 1) {
        left.tabs.splice(index, 1);
        left.current = left.tabs[Math.max(0, index - 1)];
      }
      const tab = left.current === current ? { ...current } : current;
      layout.groups.push({ tabs: [tab], current: tab });
      this.activate(1, tab.gnx);
    }
  }
}
