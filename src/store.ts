import { computed, openUrl, signal, type Signal, Storage } from "nsh";
import { AlertDialog, type TreeItem } from "nsh/base";
import { LeoEngine, NativeDialogs } from "leonsh-native";
import type {
  ExternalChangesDto,
  LeoCommandDto,
  NavEntryDto,
  OpenFileDto,
  ScriptButtonDto,
  SearchHitDto,
  TreeNodeDto,
  WorkspaceStateDto,
} from "./types";

export const MAKE_BUTTON = "script-button";
export const NAV_SCOPES = ["Entire outline", "Subtree only", "Node only"] as const;
export const FIND_SCOPES = ["Entire outline", "Subtree only", "Node only"] as const;

export interface BodySession {
  id: number;
  gnx: string;
  text: string;
  wrap: boolean;
}

export interface BodyCaret {
  line: number;
  column: number;
  carets: number;
}

export interface RevealMatch {
  gnx: string;
  anchor: { line: number; column: number };
  head: { line: number; column: number };
}

export interface FindOptionsState {
  ignoreCase: boolean;
  wholeWord: boolean;
  regexp: boolean;
  headlines: boolean;
  bodies: boolean;
  markFinds: boolean;
  markChanges: boolean;
  scope: number;
}

export function displayName(path: string): string {
  const clean = path.trim();
  if (!clean) return "Untitled.leo";
  const parts = clean.split(/[/\\]/);
  return parts[parts.length - 1] || clean;
}

function toTreeItems(nodes: TreeNodeDto[]): TreeItem[] {
  return nodes.map((n) => ({
    id: n.id,
    label: n.label,
    children: n.children.length > 0 ? toTreeItems(n.children) : undefined,
  }));
}

function indexNodes(nodes: TreeNodeDto[], out: Record<string, TreeNodeDto>) {
  for (const n of nodes) {
    out[n.id] = n;
    if (n.children.length > 0) indexNodes(n.children, out);
  }
}

export class LeoStore {
  readonly engine: LeoEngine;
  readonly state: Signal<WorkspaceStateDto>;
  readonly leoCommands: Signal<LeoCommandDto[]>;
  readonly lowerTab = signal<"log" | "nav" | "find" | "preview">("log");
  readonly editingId = signal<string | null>(null);
  readonly outlineFocusRequests = signal(0);
  readonly bodyFocusRequests = signal(0);
  readonly activePane = signal<"outline" | "body">("outline");
  readonly shortcutsOpen = signal(false);
  readonly bodyCaret = signal<BodyCaret | null>({ line: 1, column: 1, carets: 1 });
  readonly reveal = signal<RevealMatch | null>(null);
  readonly commandHistory = signal<string[]>([]);
  readonly composedPreview = signal("");

  // Nav tab state
  readonly navText = signal("");
  readonly navScope = signal(0);
  readonly navEntries = signal<NavEntryDto[]>([]);
  readonly navMessage = signal("");
  readonly navActiveKey = signal<string | null>(null);

  // Find tab state
  readonly findText = signal("");
  readonly changeText = signal("");
  readonly findMessage = signal("");
  readonly findOptions = signal<FindOptionsState>({
    ignoreCase: true,
    wholeWord: false,
    regexp: false,
    headlines: true,
    bodies: true,
    markFinds: false,
    markChanges: false,
    scope: 0,
  });

  // Body session tracking so editor preserves undo/carets while typing in the same node
  readonly session = signal<BodySession | null>(null);
  private sessionSeq = 1;
  private localBodyText = "";
  private checkingExternal = false;
  lastBodyEdit = 0;

  // Derived accessors
  readonly files;
  readonly recentFiles;
  readonly changed;
  readonly fileName;
  readonly canUndo;
  readonly canRedo;
  readonly items;
  readonly nodes;
  readonly expanded;
  readonly selectedId;
  readonly selectedNode;
  readonly selectedPath;
  readonly bodyLanguage;
  readonly bodyTabWidth;
  readonly hoistDepth;
  readonly hoistLabel;
  readonly scriptButtons;
  readonly customCommands;
  readonly chapters;
  readonly activeChapter;
  readonly allCommands;
  readonly logLines;

  constructor() {
    this.engine = new LeoEngine();
    const initial = JSON.parse(this.engine.stateJson()) as WorkspaceStateDto;
    this.state = signal<WorkspaceStateDto>(initial);
    this.leoCommands = signal<LeoCommandDto[]>(JSON.parse(this.engine.commandsJson()) as LeoCommandDto[]);

    this.files = computed(() => this.state().files);
    this.recentFiles = computed(() => this.state().recentFiles);
    this.changed = computed(() => this.state().changed);
    this.fileName = computed(() => this.state().filePath ?? "");
    this.canUndo = computed(() => this.state().canUndo);
    this.canRedo = computed(() => this.state().canRedo);
    this.items = computed(() => toTreeItems(this.state().tree));
    this.nodes = computed(() => {
      const map: Record<string, TreeNodeDto> = {};
      indexNodes(this.state().tree, map);
      return map;
    });
    this.expanded = computed(() => this.state().expanded);
    this.selectedId = computed(() => this.state().selectedId);
    this.selectedNode = computed(() => {
      const id = this.state().selectedId;
      return id !== null ? this.nodes()[id] ?? null : null;
    });
    this.selectedPath = computed(() => this.state().selectedPath);
    this.bodyLanguage = computed(() => {
      const l = this.state().selectedLanguage;
      return l === "plain" ? null : l;
    });
    this.bodyTabWidth = computed(() => this.state().selectedTabWidth);
    this.hoistDepth = computed(() => this.state().hoistDepth);
    this.hoistLabel = computed(() => this.state().hoistLabel);
    this.scriptButtons = computed(() => this.state().scriptButtons);
    this.customCommands = computed(() => this.state().customCommands);
    this.chapters = computed(() => this.state().chapters);
    this.activeChapter = computed(() => this.state().activeChapter);
    this.allCommands = computed(() => {
      const custom = this.state().customCommands.map((cc) => ({
        name: cc.name,
        does: "@command user script",
      }));
      const uiBuiltins = [
        { name: "open-url", does: "Open the @url or first HTTP(S) link in the selected node" },
        { name: "toggle-active-pane", does: "Toggle keyboard focus between Outline and Body" },
      ];
      return [...custom, ...uiBuiltins, ...this.leoCommands()];
    });
    this.logLines = computed(() => this.state().logs);

    this.syncSession(initial, true);
    void this.restoreSession();
  }

  private async restoreSession() {
    try {
      const raw = await Storage.getItem("leonsh:session");
      if (!raw) return;
      const saved = JSON.parse(raw) as { recentFiles?: string[]; openFiles?: string[]; activePath?: string | null };
      if (Array.isArray(saved.recentFiles) && saved.recentFiles.length > 0) {
        this.engine.setRecentFilesJson(JSON.stringify(saved.recentFiles));
      }
      if (Array.isArray(saved.openFiles) && saved.openFiles.length > 0) {
        let openedAny = false;
        for (const p of saved.openFiles) {
          if (typeof p === "string" && p.includes("/")) {
            const err = this.engine.openFile(p);
            if (!err) openedAny = true;
          }
        }
        if (openedAny && saved.activePath) {
          const match = (JSON.parse(this.engine.stateJson()) as WorkspaceStateDto).files.find(
            (f) => f.path === saved.activePath,
          );
          if (match) this.engine.switchFile(match.id);
        }
      }
      this.refresh(true);
    } catch {
      // Ignore corrupt or unavailable storage
    }
  }

  private persistSession() {
    const s = this.state();
    const openFiles = s.files.map((f) => f.path).filter((p) => p.includes("/"));
    const active = s.files.find((f) => f.active);
    const payload = JSON.stringify({
      recentFiles: s.recentFiles,
      openFiles,
      activePath: active && active.path.includes("/") ? active.path : null,
    });
    void Storage.setItem("leonsh:session", payload).catch(() => {});
  }

  private syncSession(next: WorkspaceStateDto, forceReset: boolean) {
    if (!next.selectedId || !next.selectedGnx) {
      this.session.set(null);
      this.localBodyText = "";
      return;
    }
    const prev = this.session();
    if (
      forceReset ||
      !prev ||
      prev.gnx !== next.selectedGnx ||
      prev.wrap !== next.selectedWrap ||
      next.selectedBody !== this.localBodyText
    ) {
      this.localBodyText = next.selectedBody;
      this.session.set({
        id: this.sessionSeq++,
        gnx: next.selectedGnx,
        text: next.selectedBody,
        wrap: next.selectedWrap,
      });
    }
  }

  refresh(forceBodyReset = false) {
    const next = JSON.parse(this.engine.stateJson()) as WorkspaceStateDto;
    this.state.set(next);
    this.syncSession(next, forceBodyReset);
    if (this.lowerTab() === "preview") {
      this.composedPreview.set(this.engine.composeScript(""));
    }
  }

  currentBodyText(): string {
    return this.localBodyText;
  }

  editBody(value: string) {
    this.localBodyText = value;
    this.lastBodyEdit = Date.now();
    this.engine.setBody(value);
    const next = JSON.parse(this.engine.stateJson()) as WorkspaceStateDto;
    this.state.set(next);
    if (this.lowerTab() === "preview") {
      this.composedPreview.set(this.engine.composeScript(""));
    }
  }

  select(id: string) {
    if (this.editingId() && this.editingId() !== id) {
      this.editingId.set(null);
    }
    this.engine.select(id);
    this.refresh();
  }

  setExpanded(ids: string[]) {
    this.engine.setExpandedIds(JSON.stringify(ids));
    this.refresh();
  }

  startRename(id?: string) {
    const target = id ?? this.selectedId();
    if (!target) return;
    if (target !== this.selectedId()) {
      this.engine.select(target);
      this.refresh();
    }
    this.editingId.set(target);
  }

  endRename(id: string, nextHeadline: string | null, refocusOutline = false) {
    if (this.editingId() !== id) return;
    this.editingId.set(null);
    if (nextHeadline !== null) {
      this.engine.setHeadline(id, nextHeadline);
      this.refresh();
    }
    if (refocusOutline) {
      this.outlineFocusRequests.update((n) => n + 1);
    }
  }

  run(command: string) {
    const trimmed = command.trim();
    if (!trimmed) return;
    const clean = trimmed.replace(/^[-!]/, "");
    if (clean === "execute-script") {
      this.runScript();
      return;
    }
    if (clean === "open-url") {
      void this.openNodeUrl();
      return;
    }
    if (clean === "toggle-active-pane") {
      this.toggleActivePane();
      return;
    }
    const custom = this.customCommands().find((cc) => cc.name === clean.toLowerCase());
    if (custom) {
      this.runScript(custom.gnx);
      return;
    }
    this.engine.runCommand(clean);
    this.refresh(clean === "undo" || clean === "redo" || clean === "revert" || clean === "refresh-from-disk");
  }

  runMinibufferCommand(raw: string) {
    const trimmed = raw.trim();
    if (!trimmed) return;
    this.commandHistory.update((h) => [trimmed, ...h.filter((x) => x !== trimmed)].slice(0, 50));
    this.run(trimmed);
  }

  insertNode(startEditing = true) {
    this.engine.runCommand("insert-node");
    this.refresh();
    if (startEditing) {
      const id = this.selectedId();
      if (id) this.editingId.set(id);
    }
  }

  insertChildNode(startEditing = true) {
    this.engine.runCommand("insert-child");
    this.refresh();
    if (startEditing) {
      const id = this.selectedId();
      if (id) this.editingId.set(id);
    }
  }

  newFile() {
    this.engine.newOutline();
    this.refresh(true);
  }

  openFile(path: string) {
    this.engine.openFile(path);
    this.refresh(true);
    this.persistSession();
  }

  switchFile(id: number) {
    this.editingId.set(null);
    this.engine.switchFile(id);
    this.refresh(true);
    this.persistSession();
  }

  async openWithDialog() {
    const path = await NativeDialogs.chooseOpenFile();
    if (path) {
      this.openFile(path);
    }
  }

  async saveActive(): Promise<boolean> {
    const currentPath = this.state().filePath;
    if (!currentPath || !currentPath.includes("/")) {
      return this.saveAsWithDialog();
    }
    const decision = await this.checkExternalChanges("beforeSave");
    if (decision !== "proceed") {
      return false;
    }
    const err = this.engine.saveFile(currentPath);
    this.refresh();
    this.persistSession();
    return err === "";
  }

  async checkExternalChanges(mode: "focus" | "beforeSave"): Promise<"proceed" | "reloaded" | "cancel"> {
    if (this.checkingExternal || this.files().length === 0) return "proceed";
    const changes = JSON.parse(this.engine.checkExternalChangesJson()) as ExternalChangesDto;
    const totalExt = changes.externalChanged.length;
    if (!changes.leoChanged && totalExt === 0) return "proceed";

    this.checkingExternal = true;
    try {
      const changedPaths: string[] = [];
      if (changes.leoChanged && changes.leoPath) changedPaths.push(changes.leoPath);
      for (const ext of changes.externalChanged) changedPaths.push(ext.path);

      const summary =
        changedPaths.length === 1
          ? changedPaths[0]
          : `${changedPaths[0]} (+${changedPaths.length - 1} more)`;
      this.engine.appendLog("info", `${summary} has changed outside Leo. Reload it?`);
      this.refresh();

      if (mode === "focus") {
        const res = await AlertDialog.show({
          title: `${displayName(changedPaths[0])} has changed outside Leo. Reload it?`,
          description: changedPaths.slice(0, 5).join("\n"),
          actions: [
            { id: "reload", label: "Reload", role: "default" },
            { id: "ignore", label: "Ignore", role: "cancel" },
          ],
        });
        if (res.action === "reload") {
          this.engine.reloadExternalChanges();
          this.refresh(true);
          return "reloaded";
        }
        this.engine.acknowledgeExternalChanges();
        return "proceed";
      }

      const res = await AlertDialog.show({
        title: `${displayName(changedPaths[0])} changed on disk outside Leo.`,
        description: `Reload external changes or overwrite with your current outline?\n${changedPaths.slice(0, 5).join("\n")}`,
        actions: [
          { id: "reload", label: "Reload from Disk", role: "default" },
          { id: "overwrite", label: "Overwrite", role: "destructive" },
          { id: "cancel", label: "Cancel", role: "cancel" },
        ],
      });
      if (res.action === "reload") {
        this.engine.reloadExternalChanges();
        this.refresh(true);
        return "reloaded";
      }
      if (res.action === "overwrite") {
        this.engine.acknowledgeExternalChanges();
        return "proceed";
      }
      return "cancel";
    } finally {
      this.checkingExternal = false;
    }
  }

  async saveAsWithDialog(): Promise<boolean> {
    const suggested = displayName(this.state().filePath ?? "untitled.leo");
    const path = await NativeDialogs.chooseSaveFile(suggested);
    if (!path) return false;
    const err = this.engine.saveFile(path);
    this.refresh();
    this.persistSession();
    return err === "";
  }

  async closeWithPrompt(file: OpenFileDto) {
    if (file.changed) {
      const name = displayName(file.path);
      const res = await AlertDialog.show({
        title: `Save changes to "${name}" before closing?`,
        description: "Your changes will be lost if you don't save them.",
        actions: [
          { id: "save", label: "Save", role: "default" },
          { id: "discard", label: "Don't Save", role: "destructive" },
          { id: "cancel", label: "Cancel", role: "cancel" },
        ],
      });
      if (!res.action || res.action === "cancel") return;
      if (res.action === "save") {
        this.engine.switchFile(file.id);
        this.refresh(true);
        const saved = await this.saveActive();
        if (!saved) return;
      }
    }
    this.engine.closeFile(file.id);
    this.refresh(true);
    this.persistSession();
  }

  async closeActiveWithPrompt() {
    const active = this.files().find((f) => f.active);
    if (active) await this.closeWithPrompt(active);
  }

  canRefreshFromDisk(): boolean {
    return this.state().selectedIsAtFile;
  }

  async refreshFromDiskWithPrompt() {
    if (!this.canRefreshFromDisk()) return;
    const headline = this.state().selectedHeadline;
    const res = await AlertDialog.show({
      title: `Refresh "${headline}" from disk?`,
      description: "Syncs disk changes back into the outline (@clean / @file / @edit).",
      actions: [
        { id: "refresh", label: "Refresh", role: "default" },
        { id: "cancel", label: "Cancel", role: "cancel" },
      ],
    });
    if (res.action === "refresh") {
      this.run("refresh-from-disk");
    }
  }

  toggleActivePane() {
    if (this.activePane() === "body") {
      this.activePane.set("outline");
      this.outlineFocusRequests.update((n) => n + 1);
    } else {
      this.activePane.set("body");
      this.bodyFocusRequests.update((n) => n + 1);
    }
  }

  extractNodeUrl(posId?: string): string | null {
    const id = posId ?? this.selectedId();
    if (!id) return null;
    const node = this.nodes()[id];
    if (!node) return null;
    const h = node.label.trim();
    if (h.startsWith("@url ")) {
      const rest = h.slice(5).trim();
      if (/^(https?:|mailto:)/i.test(rest)) return rest;
    }
    const body = this.engine.getBodyAt(id);
    const m = body.match(/https?:\/\/[^\s<>)"']+/i);
    return m ? m[0] : null;
  }

  async openNodeUrl(posId?: string): Promise<boolean> {
    const url = this.extractNodeUrl(posId);
    if (!url) {
      this.engine.appendLog("info", "No @url or HTTP(S) link found in selected node.");
      this.refresh();
      return false;
    }
    try {
      await openUrl(url);
      this.engine.appendLog("info", `opened URL: ${url}`);
      this.refresh();
      return true;
    } catch (err) {
      this.engine.appendLog("error", `openUrl failed: ${String(err)}`);
      this.refresh();
      return false;
    }
  }

  runScript(gnx = "") {
    const code = this.engine.composeScript(gnx);
    if (!code.trim()) {
      this.engine.appendLog("info", "Execute script: node is empty.");
      this.lowerTab.set("log");
      this.refresh();
      return;
    }

    const lang = this.engine.scriptLanguage(gnx);
    if (lang === "python") {
      this.engine.runPythonScript(gnx);
      this.lowerTab.set("log");
      this.refresh(true);
      return;
    }

    const captured: { kind: "log" | "info" | "error"; text: string }[] = [];
    const fmt = (args: unknown[]) =>
      args.map((a) => (typeof a === "string" ? a : JSON.stringify(a))).join(" ");
    const emit = (kind: "log" | "info" | "error", args: unknown[]) => {
      captured.push({ kind, text: fmt(args) });
    };

    const g = {
      es: (...args: unknown[]) => emit("log", args),
      es_print: (...args: unknown[]) => emit("log", args),
      note: (...args: unknown[]) => emit("info", args),
      warning: (...args: unknown[]) => emit("error", args),
      error: (...args: unknown[]) => emit("error", args),
    };

    const makePos = (id: string): Record<string, unknown> => ({
      get gnx() {
        return store.nodes()[id]?.gnx ?? "";
      },
      pos: id,
      get h() {
        return store.nodes()[id]?.label ?? "";
      },
      set h(val: string) {
        store.engine.setHeadline(id, String(val));
        store.refresh();
      },
      get b() {
        return store.engine.getBodyAt(id);
      },
      set b(val: string) {
        store.engine.setBodyAt(id, String(val));
        store.refresh(true);
      },
      isMarked: () => store.nodes()[id]?.is_marked ?? false,
      setMarked: (val = true) => {
        store.engine.setMarkedAt(id, Boolean(val));
        store.refresh();
      },
      isCloned: () => store.nodes()[id]?.is_clone ?? false,
      parent: () => {
        const slash = id.lastIndexOf("/");
        return slash > 0 ? makePos(id.slice(0, slash)) : null;
      },
      children: () => (store.nodes()[id]?.children ?? []).map((ch) => makePos(ch.id)),
      subtree: () => {
        const prefix = `${id}/`;
        return Object.keys(store.nodes())
          .filter((k) => k.startsWith(prefix))
          .map((k) => makePos(k));
      },
      self_and_subtree: () => {
        const prefix = `${id}/`;
        return [makePos(id), ...Object.keys(store.nodes()).filter((k) => k.startsWith(prefix)).map((k) => makePos(k))];
      },
      insertAsLastChild: (headline = "New Child") => {
        const newId = store.engine.insertChildAt(id, String(headline));
        store.refresh();
        return newId ? makePos(newId) : null;
      },
      insertAfter: (headline = "New Node") => {
        const newId = store.engine.insertAfterAt(id, String(headline));
        store.refresh();
        return newId ? makePos(newId) : null;
      },
      clone: () => {
        const newId = store.engine.cloneAt(id);
        store.refresh();
        return newId ? makePos(newId) : null;
      },
      doDelete: () => {
        const ok = store.engine.deleteAt(id);
        store.refresh();
        return ok;
      },
    });

    const selId = this.selectedId();
    const p = selId ? makePos(selId) : null;
    const c = {
      p,
      fileName: () => this.fileName(),
      all_positions: () => Object.keys(this.nodes()).map((id) => makePos(id)),
      all_unique_nodes: () => {
        const seen = new Set<string>();
        const out: Record<string, unknown>[] = [];
        for (const [id, n] of Object.entries(this.nodes())) {
          if (!seen.has(n.gnx)) {
            seen.add(n.gnx);
            out.push(makePos(id));
          }
        }
        return out;
      },
      selectPosition: (pos: { pos?: string } | null) => {
        if (pos?.pos) {
          this.engine.revealAndSelect(pos.pos);
          this.refresh();
        }
      },
      save: () => void this.saveActive(),
      doCommandByName: (cmd: string) => this.run(cmd),
      redraw: () => this.refresh(true),
    };

    const log = (...args: unknown[]) => emit("log", args);

    let fn: Function;
    try {
      fn = new Function("g", "c", "p", "engine", "log", "print", code);
    } catch (compileErr) {
      // If not explicitly JS/TS and syntax isn't valid JS (e.g. Python syntax), run via python3
      if (lang !== "javascript" && lang !== "typescript") {
        this.engine.runPythonScript(gnx);
        this.lowerTab.set("log");
        this.refresh(true);
        return;
      }
      this.engine.appendLog("error", `script syntax error: ${String(compileErr)}`);
      this.lowerTab.set("log");
      this.refresh();
      return;
    }

    try {
      const res = fn(g, c, p, this.engine, log, log);
      for (const entry of captured) {
        this.engine.appendLog(entry.kind, entry.text);
      }
      if (res !== undefined) {
        this.engine.appendLog("log", typeof res === "string" ? res : JSON.stringify(res));
      } else if (captured.length === 0) {
        this.engine.appendLog("info", "script finished.");
      }
    } catch (err) {
      this.engine.appendLog("error", `script error: ${String(err)}`);
    }
    this.lowerTab.set("log");
    this.refresh(true);
  }

  clickScriptButton(button: ScriptButtonDto, choiceGnx?: string) {
    if (button.name === MAKE_BUTTON) {
      this.run("script-button");
      return;
    }
    this.runScript(choiceGnx ?? button.gnx);
  }

  goToButtonScript(button: ScriptButtonDto) {
    if (!button.gnx) return;
    this.engine.gotoGnx(button.gnx);
    this.refresh();
  }

  removeButton(button: ScriptButtonDto) {
    if (button.name === MAKE_BUTTON || !button.gnx) return;
    this.engine.removeScriptButton(button.gnx);
    this.refresh();
  }

  // ---- Nav tab ----
  navSearch(query: string, includeBodies: boolean) {
    const q = query.trim();
    if (!q) {
      this.navEntries.set([]);
      this.navMessage.set("");
      return;
    }
    const raw = this.engine.navSearchJson(q, includeBodies, this.navScope());
    const entries = JSON.parse(raw) as NavEntryDto[];
    this.navEntries.set(entries);
    this.navMessage.set(
      entries.length === 0
        ? "No matches"
        : `${entries.length} result${entries.length === 1 ? "" : "s"}${includeBodies ? " (headlines & bodies)" : " (headlines)"}`,
    );
  }

  navList(kind: "marked" | "changed" | "history") {
    const raw = this.engine.navListJson(kind);
    const entries = JSON.parse(raw) as NavEntryDto[];
    this.navEntries.set(entries);
    const label = kind === "marked" ? "marked" : kind === "changed" ? "changed" : "visited";
    this.navMessage.set(entries.length === 0 ? `No ${label} nodes` : `${entries.length} ${label} node${entries.length === 1 ? "" : "s"}`);
  }

  navGoTo(entry: NavEntryDto) {
    this.navActiveKey.set(entry.key);
    this.engine.revealAndSelect(entry.pos_id);
    this.refresh();
    if (entry.kind === "body" && entry.line > 0) {
      this.reveal.set({
        gnx: entry.gnx,
        anchor: { line: entry.line - 1, column: entry.column },
        head: { line: entry.line - 1, column: entry.column + Math.max(entry.len, 1) },
      });
    }
  }

  // ---- Outline Find tab ----
  private buildSearchOptsJson(): string {
    const o = this.findOptions();
    return JSON.stringify({
      query: this.findText(),
      case_sensitive: !o.ignoreCase,
      whole_word: o.wholeWord,
      regexp: o.regexp,
      search_headline: o.headlines,
      search_body: o.bodies,
      scope: o.scope,
      mark_finds: o.markFinds,
      mark_changes: o.markChanges,
    });
  }

  outlineFind(direction: "next" | "previous") {
    if (!this.findText()) return;
    const raw = this.engine.findStepJson(this.buildSearchOptsJson(), direction === "next");
    const hit = JSON.parse(raw) as SearchHitDto | null;
    if (!hit) {
      this.findMessage.set("Not found");
      return;
    }
    this.refresh();
    this.findMessage.set(hit.in_headline ? `Matched headline: ${hit.headline}` : `${hit.headline} · L${hit.line}`);
    if (!hit.in_headline && hit.line > 0) {
      this.reveal.set({
        gnx: hit.gnx,
        anchor: { line: hit.line - 1, column: hit.column },
        head: { line: hit.line - 1, column: hit.column + Math.max(hit.len, 1) },
      });
    }
  }

  outlineReplace(thenFind: boolean) {
    if (!this.findText()) return;
    const raw = this.engine.replaceOneJson(this.buildSearchOptsJson(), this.changeText(), thenFind);
    const res = JSON.parse(raw) as { replaced: boolean; next: SearchHitDto | null };
    this.refresh(true);
    if (!res.replaced) {
      this.findMessage.set("No match in current node");
    } else if (res.next) {
      this.findMessage.set(`Replaced · next: ${res.next.headline}`);
    } else {
      this.findMessage.set("Replaced 1");
    }
  }

  outlineReplaceAll() {
    if (!this.findText()) return;
    const count = this.engine.replaceAllJson(this.buildSearchOptsJson(), this.changeText());
    this.refresh(true);
    this.findMessage.set(`Replaced ${count}`);
  }

  outlineCloneFind() {
    if (!this.findText().trim()) return;
    const err = this.engine.cloneFindJson(this.buildSearchOptsJson());
    this.refresh();
    this.findMessage.set(err || "Clone-Find created Found node");
  }
}

export const store = new LeoStore();
