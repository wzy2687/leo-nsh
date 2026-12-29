import { colorScheme, computed, effect, openUrl, signal, type Signal, Storage, untracked } from "nsh";
import { AlertDialog, type TreeItem } from "nsh/base";
import { LeoEngine, NativeDialogs } from "leonsh-native";
import { BodyTabs, type BodySession } from "./bodyTabs";
import { describeSaveHooks, type HookNote, type SnapshotHook } from "./saveHooks";
import { settings } from "./settings";
import { WorkspaceSync } from "./workspaceSync";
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
// Local opt-in only. An outline's @settings must never grant AI access.
const AI_AUTO_KEY = "leonsh:ai-auto-connect";
const AUTO_SAVE_MS = 5000;
export const NAV_SCOPES = ["Entire outline", "Subtree only", "Node only"] as const;
export const FIND_SCOPES = ["Entire outline", "Subtree only", "Node only"] as const;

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

/** Whether `path` names a file in a folder (with "/" or, on Windows, "\\"), not just an outline that was never saved ("Untitled.leo"). */
export function isFilePath(path: string | null | undefined): path is string {
  return typeof path === "string" && /[\\/]/.test(path);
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
    // The core sends the rows that show, not what is inside closed nodes: such a node still
    // has children, which arrive when it is opened.
    expandable: n.has_children && n.children.length === 0 ? true : undefined,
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
  readonly lowerTab = signal<"log" | "nav" | "find" | "sync">("log");
  readonly workspaceSync = new WorkspaceSync(this);
  readonly previewOpen = signal(false);
  readonly browserPreviewOpen = signal(false);
  readonly aiConnected = signal(false);
  readonly aiSetupOpen = signal(false);
  readonly aiAutomatic = signal(false);
  readonly aiStorageError = signal("");
  private aiPreferenceWrite?: Promise<void>;
  private aiSession?: { file: number };
  private promptCount = 0;
  private lastBodyEdit = 0;
  private previewUrl?: string;
  readonly outlineRevealRequests = signal(0);
  readonly editingId = signal<string | null>(null);
  /** The text of the headline that is being typed: its editor sets this while it is there. */
  renameDraft: (() => string) | null = null;
  private leaving: Promise<boolean> | null = null;
  // One deadline per outline. A string means the save needs manual attention.
  private autoSaves = new Map<number, { timer: ReturnType<typeof setTimeout> } | string>();
  readonly outlineFocusRequests = signal(0);
  readonly bodyFocusRequests = signal(0);
  readonly activePane = signal<"outline" | "body">("outline");
  readonly shortcutsOpen = signal(false);
  readonly settingsOpen = signal(false);
  readonly bodyCaret = signal<BodyCaret | null>({ line: 1, column: 1, carets: 1 });
  readonly reveal = signal<RevealMatch | null>(null);
  readonly commandHistory = signal<string[]>([]);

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

  readonly bodyTabs = new BodyTabs(this);
  private checkingExternal = false;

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
  readonly bodyWrap;
  readonly bodyWrapSource;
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
    this.bodyWrap = computed(() => this.state().selectedWrap);
    this.bodyWrapSource = computed(() => this.state().selectedWrapDirective ??
      (settings.outlineValue("body_pane_wraps") !== undefined ? "@settings" : null));
    this.hoistDepth = computed(() => this.state().hoistDepth);
    this.hoistLabel = computed(() => this.state().hoistLabel);
    this.scriptButtons = computed(() => this.state().scriptButtons);
    this.customCommands = computed(() => this.state().customCommands);
    this.chapters = computed(() => this.state().chapters);
    this.activeChapter = computed(() => this.state().activeChapter);
    this.allCommands = computed(() => {
      const custom = this.state().customCommands.map((cc) => ({
        name: cc.name,
        does: {
          document: "@command · This outline / @settings",
          personal: `@command · ${displayName(this.personalSettingsPath())}`,
          builtin: "@command · Built-in",
          legacy: "@command · This outline",
        }[cc.source],
      }));
      const uiBuiltins = [
        { name: "show-ai-setup", does: "Set up automatic AI access and copy the Skill installation prompt" },
        { name: "connect-ai", does: "Allow AI access to this outline until you switch tabs" },
        { name: "disconnect-ai", does: "Disconnect AI and turn off automatic access" },
        { name: "show-settings", does: "Open the settings: appearance, theme, editor, outline, shortcuts" },
        { name: "sync-status", does: "Show the workspace sync panel" },
        { name: "sync-now", does: "Sync the configured workspace now" },
        { name: "toggle-dark-mode", does: "Switch between the light and the dark appearance" },
        { name: "open-url", does: "Open the @url or first HTTP(S) link in the selected node" },
        { name: "toggle-active-pane", does: "Toggle keyboard focus between Outline and Body" },
      ];
      return [...custom, ...uiBuiltins, ...this.leoCommands()];
    });
    this.logLines = computed(() => this.state().logs);

    this.bodyTabs.sync(initial);
    void this.restoreSession().then(() => {
      void this.restoreAI();
      void this.workspaceSync.restore();
    });
  }

  syncBusy(applying = true) {
    return !!this.leaving || !!this.promptCount || this.checkingExternal ||
      !!this.editingId() || (applying && Date.now() - this.lastBodyEdit < 900);
  }

  refreshAfterSync(changed: number[]) {
    const active = this.state().activeFileId;
    if (active !== null && changed.includes(active)) {
      this.clearNav();
      this.reveal.set(null);
      this.outlineRevealRequests.update((n) => n + 1);
    }
    this.refresh();
    this.persistSession();
  }

  readonly personalSettingsPath = signal("");
  private personalRevision = 0;

  connectPersonalSettings() {
    this.engine.loadPersonalSettings();
    this.refresh();
    settings.connectPersonalSettings((edits) => {
      const error = this.engine.updatePersonalSettingsJson(edits);
      this.refresh();
      return error;
    });
    this.adoptEarlierSettings();
  }

  /**
   * Builds before the personal file had a folder of its own kept the user's settings in Leo
   * Editor's `myLeoSettings.leo`. The first start with an empty personal file takes them over, so
   * an update does not put the theme and the rest back to the defaults. That file is only read.
   */
  private adoptEarlierSettings() {
    const found = this.engine.legacyPersonalSettingsJson();
    if (!found) return;
    const earlier = JSON.parse(found) as { path: string; scripts: number };
    const taken = settings.adoptEarlier(earlier);
    if (!taken) return;
    const scripts = earlier.scripts
      ? ` Its ${earlier.scripts === 1 ? "script was" : `${earlier.scripts} scripts were`} not taken: copy the @command and @on-save nodes you still want.`
      : "";
    this.engine.logInfo(`Took ${taken === 1 ? "1 setting" : `${taken} settings`} of an earlier LeoNSH from ${earlier.path}.${scripts}`);
    this.refresh();
  }

  /**
   * Hands the user's settings to the core, now and whenever one changes: the core uses the tab
   * width, wrapping, default language, node ID format, Leo ID and Python program. Scripts read them all.
   * Call once, where the app renders.
   */
  followSettings() {
    effect(() => {
      const json = settings.coreJson();
      untracked(() => {
        this.engine.setUserSettingsJson(json);
        this.refresh();
      });
    });
  }

  private async restoreSession() {
    try {
      await settings.loaded;
      this.engine.setUserSettingsJson(settings.coreJson());
      const raw = await Storage.getItem("leonsh:session");
      if (!raw) return;
      const saved = JSON.parse(raw) as { recentFiles?: string[]; openFiles?: string[]; activePath?: string | null };
      if (Array.isArray(saved.recentFiles) && saved.recentFiles.length > 0) {
        this.engine.setRecentFilesJson(JSON.stringify(saved.recentFiles));
      }
      if (settings.bool("restore_session") && Array.isArray(saved.openFiles) && saved.openFiles.length > 0) {
        let openedAny = false;
        for (const p of saved.openFiles) {
          if (isFilePath(p)) {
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
    const openFiles = s.files.map((f) => f.path).filter((p) => isFilePath(p));
    const active = s.files.find((f) => f.active);
    const payload = JSON.stringify({
      recentFiles: s.recentFiles,
      openFiles,
      activePath: active && isFilePath(active.path) ? active.path : null,
    });
    void Storage.setItem("leonsh:session", payload).catch(() => {});
  }

  refresh(forceBodyReset = false) {
    const next = JSON.parse(this.engine.stateJson()) as WorkspaceStateDto;
    const switched = next.activeFileId !== this.state().activeFileId;
    if (next.personalRevision !== this.personalRevision) {
      this.personalRevision = next.personalRevision;
      const personal = JSON.parse(this.engine.personalSettingsJson());
      this.personalSettingsPath.set(personal.path ?? "");
      settings.reloadPersonalSettings(personal);
      this.engine.setUserSettingsJson(settings.coreJson());
    }
    settings.setOutlineSettings(next.outlineSettings ?? {});
    this.state.set(next);
    this.syncAutoSaves(next.files);
    if (this.aiSession && this.aiSession.file !== next.activeFileId) this.stopAISession();
    if (switched && this.aiAutomatic() && !this.leaving) this.startAISession();
    this.bodyTabs.sync(next, { reset: forceBodyReset });
    this.syncBrowserPreview();
    // The Nav tab's results are of the outline they were found in: another one has none of them.
    const active = next.files.find((f) => f.active)?.id ?? null;
    if (this.navFile !== null && this.navFile !== active) this.clearNav();
  }

  toggleWordWrap() {
    if (this.bodyWrapSource() || this.selectedId() === null) return;
    if (!settings.set("body_pane_wraps", !this.bodyWrap())) this.settingsOpen.set(true);
  }

  togglePreview() {
    this.previewOpen.update((open) => !open);
  }

  private async restoreAI() {
    // Wait for session restore so only the final active document is published.
    const enabled = await Storage.getItem(AI_AUTO_KEY).catch(() => null);
    if (enabled !== "1" || this.aiPreferenceWrite || this.leaving) return;
    this.aiAutomatic.set(true);
    this.startAISession();
  }

  private rememberAI(enabled: boolean) {
    this.aiAutomatic.set(enabled);
    this.aiStorageError.set("");
    const previous = this.aiPreferenceWrite ?? Promise.resolve();
    this.aiPreferenceWrite = previous.then(async () => {
      if (enabled) await Storage.setItem(AI_AUTO_KEY, "1");
      else await Storage.removeItem(AI_AUTO_KEY);
    }).catch(() => {
      if (enabled !== this.aiAutomatic()) return;
      const message = "Could not save the AI preference. Check it again after restarting.";
      this.aiStorageError.set(message);
      this.engine.appendLog("error", message);
      this.lowerTab.set("log");
      this.refresh();
    });
  }

  enableAutomaticAI() {
    this.rememberAI(true);
    this.startAISession();
  }

  disconnectAI() {
    this.stopAISession();
    this.rememberAI(false);
  }

  private startAISession() {
    const file = this.state().activeFileId;
    if (file === null || this.aiSession) return;
    if (this.engine.startAiBridge()) {
      this.aiSession = { file };
      this.aiConnected.set(true);
      void this.listenForAI(this.aiSession);
    } else {
      this.lowerTab.set("log");
      this.refresh();
    }
  }

  stopAISession() {
    if (!this.aiSession) return;
    this.aiSession = undefined;
    this.aiConnected.set(false);
    this.engine.stopAiBridge();
  }

  private async listenForAI(session: { file: number }) {
    try {
      while (this.aiSession === session && await this.engine.waitForAiRequest()) {
        if (this.aiSession !== session) return;
        const busy = !!this.leaving || this.checkingExternal || this.promptCount > 0 ||
          !!this.editingId() || Date.now() - this.lastBodyEdit < 600;
        if (this.engine.processAiRequest(busy)) {
          this.refresh();
          this.outlineRevealRequests.update(n => n + 1);
        }
      }
    } finally {
      if (this.aiSession === session) this.stopAISession();
    }
  }

  private async prompt(options: Parameters<typeof AlertDialog.show>[0]) {
    this.promptCount++;
    try {
      return await AlertDialog.show(options);
    } finally {
      this.promptCount--;
    }
  }

  async previewSubtree(view: "markdown" | "mindmap" = "markdown") {
    this.takeRename();
    const url = view === "mindmap" ? this.engine.startMindMapPreview() : this.engine.startBrowserPreview();
    if (!url) {
      this.lowerTab.set("log");
      this.refresh();
      return;
    }
    this.browserPreviewOpen.set(true);
    if (url !== this.previewUrl) {
      this.previewUrl = url;
      void this.followPreview(url);
    }
    const result = await openUrl(url).catch(() => ({ opened: false }));
    if (!result.opened && this.browserPreviewOpen()) {
      this.engine.appendLog("error", "Open the preview in your browser: " + url);
      this.lowerTab.set("log");
      this.refresh();
    }
  }

  private async followPreview(url: string) {
    while (await this.engine.waitForPreviewClick()) {
      if (this.previewUrl !== url) return;
      this.takeRename();
      const previousFile = this.state().activeFileId;
      if (!this.engine.followPreviewClick()) continue;
      this.refresh();
      // Reveal even a second click on the same node after scrolling away.
      this.outlineRevealRequests.update(n => n + 1);
      if (this.state().activeFileId !== previousFile) this.persistSession();
    }
  }

  private syncBrowserPreview() {
    if (this.browserPreviewOpen() && !this.engine.syncBrowserPreview()) {
      this.previewUrl = undefined;
      this.browserPreviewOpen.set(false);
    }
  }

  stopBrowserPreview() {
    this.previewUrl = undefined;
    this.engine.stopBrowserPreview();
    this.browserPreviewOpen.set(false);
  }

  editBody(session: BodySession, value: string) {
    // Ignore late callbacks from an editor removed by a tab or file switch.
    const tabs = this.bodyTabs;
    const tab = session.tab;
    if (tabs.panel(tab.key) !== tab || tab.session() !== session) return;
    if (tabs.active() !== tab.key && !tabs.activate(tab.key, false)) return;
    if (tab.session() !== session || this.state().selectedGnx !== tab.gnx) return;
    session.text = value;
    this.lastBodyEdit = Date.now();
    tab.lastEdit.set(this.lastBodyEdit);
    this.engine.setBody(value);
    const next = JSON.parse(this.engine.stateJson()) as WorkspaceStateDto;
    settings.setOutlineSettings(next.outlineSettings ?? {});
    this.state.set(next);
    this.syncAutoSaves(next.files);
    tabs.sync(next, { typing: true });
    this.syncBrowserPreview();
  }

  select(id: string) {
    if (this.editingId() !== id) this.takeRename();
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

  /**
   * Takes the headline that is being typed, as Return would: before anything else is done to
   * the outline. (What comes next may take the editor away, or move another node to the place
   * the editor is at, and the text would be lost or given to that node.)
   */
  takeRename() {
    const id = this.editingId();
    if (id === null) return;
    const draft = this.renameDraft?.();
    this.editingId.set(null);
    if (draft !== undefined && draft !== this.nodes()[id]?.label) {
      this.engine.setHeadline(id, draft);
      this.refresh();
    }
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
    this.takeRename();
    const clean = trimmed.replace(/^[-!]/, "");
    if (clean === "show-ai-setup") return this.aiSetupOpen.set(true);
    if (clean === "sync-now" || clean === "sync-status") {
      this.lowerTab.set("sync");
      if (clean === "sync-now") void this.workspaceSync.run(true);
      return;
    }
    if (clean === "connect-ai") return this.startAISession();
    if (clean === "disconnect-ai") return this.disconnectAI();
    if (clean.toLowerCase() === "save") {
      void this.saveActive();
      return;
    }
    if (/^save-as(?:\s|$)/i.test(clean)) {
      const target = clean.slice(7).trim();
      const id = this.state().activeFileId;
      if (!target) void this.saveAsWithDialog();
      else if (id !== null) void this.saveTo(id, target);
      return;
    }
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
    if (clean === "show-settings" || clean === "settings") {
      this.settingsOpen.set(true);
      return;
    }
    if (clean === "toggle-dark-mode") {
      settings.set("color_scheme", colorScheme() === "dark" ? "light" : "dark");
      return;
    }
    const custom = this.customCommands().find((cc) => cc.name === clean.toLowerCase());
    if (custom) {
      this.engine.runCommand("@command " + clean);
      this.refresh();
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
    this.takeRename();
    this.engine.runCommand("insert-node");
    this.refresh();
    if (startEditing) {
      const id = this.selectedId();
      if (id) this.editingId.set(id);
    }
  }

  insertChildNode(startEditing = true) {
    this.takeRename();
    this.engine.runCommand("insert-child");
    this.refresh();
    if (startEditing) {
      const id = this.selectedId();
      if (id) this.editingId.set(id);
    }
  }

  newFile() {
    this.takeRename();
    this.engine.newOutline();
    this.refresh(true);
  }

  openFile(path: string) {
    this.takeRename();
    this.engine.openFile(path);
    this.refresh(true);
    this.persistSession();
  }

  switchFile(id: number) {
    this.takeRename();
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

  private syncAutoSaves(files: OpenFileDto[]) {
    // Keep the first deadline while typing or switching tabs. A manual save,
    // revert or closed file cancels it. Untitled files have no destination.
    for (const [id, pending] of this.autoSaves) {
      if (files.some(f => f.id === id && f.changed && f.hasPath)) continue;
      if (typeof pending !== "string") clearTimeout(pending.timer);
      this.autoSaves.delete(id);
    }
    for (const file of files) {
      if (file.changed && file.hasPath && !this.autoSaves.has(file.id)) {
        this.scheduleAutoSave(file.id, AUTO_SAVE_MS);
      }
    }
  }

  private scheduleAutoSave(id: number, delay: number) {
    const timer = setTimeout(() => {
      const file = this.files().find(f => f.id === id);
      if (!file?.changed || !file.hasPath) return;
      if (this.leaving || this.promptCount || this.checkingExternal || (file.active && this.editingId())) {
        this.scheduleAutoSave(id, 500);
        return;
      }
      this.tryAutoSave(file);
    }, delay);
    this.autoSaves.set(id, { timer });
  }

  private tryAutoSave(file: OpenFileDto): string {
    const pending = this.autoSaves.get(file.id);
    if (typeof pending === "string") return pending;
    if (pending) clearTimeout(pending.timer);
    const error = this.engine.autoSaveFile(file.id);
    // Do not run a failing hook (or a save2 that edits the outline) in a loop.
    if (error) {
      this.autoSaves.set(file.id, error);
      this.engine.appendLog("error", `Auto-save paused for ${displayName(file.path)}. ${error}`);
      this.lowerTab.set("log");
    }
    this.refresh();
    if (!error) {
      this.persistSession();
      this.workspaceSync.saved();
    }
    return error;
  }

  stopAutoSaves() {
    for (const pending of this.autoSaves.values()) {
      if (typeof pending !== "string") clearTimeout(pending.timer);
    }
    this.autoSaves.clear();
  }

  async saveActive(): Promise<boolean> {
    this.takeRename();
    const currentPath = this.state().filePath;
    if (!currentPath || !this.files().some(f => f.active && f.hasPath)) {
      return this.saveAsWithDialog();
    }
    const docId = this.state().activeFileId;
    const decision = await this.checkExternalChanges("beforeSave");
    if (decision !== "proceed") {
      return false;
    }
    // By its id, as Save As does: the outline the save was asked for, whichever one is shown.
    return docId !== null && this.saveTo(docId, currentPath);
  }

  async checkExternalChanges(mode: "focus" | "beforeSave"): Promise<"proceed" | "reloaded" | "cancel"> {
    if (this.checkingExternal) return "cancel";
    if (this.files().length === 0) return "proceed";
    if (mode === "focus" && !settings.bool("check_external_changes")) return "proceed";
    const changes = JSON.parse(this.engine.checkExternalChangesJson(mode === "focus")) as ExternalChangesDto;
    const totalExt = changes.externalChanged.length;
    if (!changes.leoChanged && totalExt === 0) return "proceed";

    this.checkingExternal = true;
    // The question is about the outline that is shown now. If another one is shown by the time
    // it is answered, the answer is not carried out on that one.
    const askedFor = this.state().activeFileId;
    const moved = () => {
      if (this.state().activeFileId === askedFor) return false;
      this.engine.appendLog("info", "Another outline is shown now: nothing was reloaded or written.");
      this.refresh();
      return true;
    };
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
        const res = await this.prompt({
          title: `${displayName(changedPaths[0])} has changed outside Leo. Reload it?`,
          description: changedPaths.slice(0, 5).join("\n"),
          actions: [
            { id: "reload", label: "Reload", role: "default" },
            { id: "ignore", label: "Ignore", role: "cancel" },
          ],
        });
        if (moved()) return "cancel";
        if (res.action === "reload") {
          this.engine.reloadExternalChanges();
          this.refresh(true);
          return "reloaded";
        }
        this.engine.acknowledgeExternalChanges();
        return "proceed";
      }

      const res = await this.prompt({
        title: `${displayName(changedPaths[0])} changed on disk outside Leo.`,
        description: `Reload external changes or overwrite with your current outline?\n${changedPaths.slice(0, 5).join("\n")}`,
        actions: [
          { id: "reload", label: "Reload from Disk", role: "default" },
          { id: "overwrite", label: "Overwrite", role: "destructive" },
          { id: "cancel", label: "Cancel", role: "cancel" },
        ],
      });
      if (moved()) return "cancel";
      if (res.action === "reload") {
        this.engine.reloadExternalChanges();
        this.refresh(true);
        return "reloaded";
      }
      if (res.action === "overwrite") {
        // The save that follows writes the outline over the files that changed.
        this.engine.overwriteExternalChanges();
        return "proceed";
      }
      return "cancel";
    } finally {
      this.checkingExternal = false;
    }
  }

  async saveAsWithDialog(): Promise<boolean> {
    this.takeRename();
    const docId = this.state().activeFileId;
    if (docId === null) return false;
    const suggested = displayName(this.state().filePath ?? "untitled.leo");
    this.promptCount++;
    try {
      const path = await NativeDialogs.chooseSaveFile(suggested);
      if (!path) return false;
      return await this.saveTo(docId, path);
    } finally {
      this.promptCount--;
    }
  }

  private async saveTo(docId: number, path: string): Promise<boolean> {
    const snapshot = this.engine.pendingSaveHooks(docId, path);
    if (snapshot) {
      const [, hooks] = JSON.parse(snapshot) as [string, SnapshotHook[]];
      const notes = JSON.parse(this.engine.pendingSaveHookNotes(docId, path) || "[]") as HookNote[];
      const exports = hooks.map((h) => (h.action.kind === "command" ? h.action.params?.output : null)).filter(Boolean);
      const warning = exports.length ? `\nScript output replaces existing files at\n${exports.join("\n")}` : "";
      const res = await this.prompt({
        title: `Run local save hooks for "${displayName(path)}"?`,
        description: `These scripts can run commands and change files. Only trust scripts you have reviewed. Trust lasts for this tab, unchanged scripts and this destination.\n${path}${warning}\n\n${describeSaveHooks(hooks, notes)}`,
        actions: [
          { id: "skip", label: "Skip Local Hooks", role: "default" },
          { id: "trust", label: "Trust and Save" },
          { id: "cancel", label: "Cancel", role: "cancel" },
        ],
      });
      if (res.action !== "trust" && res.action !== "skip") return false;
      if (!this.engine.decideSaveHooks(docId, path, snapshot, res.action === "trust")) {
        this.engine.appendLog("error", "Save canceled because the outline or its hooks changed. Review them and save again.");
        this.refresh();
        return false;
      }
    }
    const err = this.engine.saveFileById(docId, path);
    this.refresh();
    this.persistSession();
    if (!err) this.workspaceSync.saved();
    return err === "";
  }

  /** Save before window close or Quit, including outlines in background tabs. */
  confirmLeaving(): Promise<boolean> {
    if (this.leaving) return this.leaving;
    if (this.promptCount || this.checkingExternal) return Promise.resolve(false);
    this.leaving = this.saveBeforeLeaving().then(async (ok) => {
      if (ok) {
        this.workspaceSync.close();
        this.stopAutoSaves();
        this.stopAISession();
        this.stopBrowserPreview();
        await this.aiPreferenceWrite;
        await this.bodyTabs.flush();
      }
      return ok;
    }).finally(() => {
      this.leaving = null;
    });
    return this.leaving;
  }

  private async saveBeforeLeaving(): Promise<boolean> {
    this.takeRename();
    for (const file of this.files().filter((f) => f.changed)) {
      if (!(await this.saveBeforeClose(file.id))) return false;
    }
    return true;
  }

  private async saveBeforeClose(id: number): Promise<boolean> {
    const file = this.files().find(f => f.id === id);
    if (!file?.changed) return true;
    const error = file.hasPath ? this.tryAutoSave(file) : "";
    if (file.hasPath && !error) return true;
    const res = await this.prompt({
      title: `Save changes to "${displayName(file.path)}" before closing?`,
      description: (error ? error + "\n" : "") + "Your changes will be lost if you don't save them.",
      actions: [
        { id: "save", label: "Save", role: "default" },
        { id: "discard", label: "Don't Save", role: "destructive" },
        { id: "cancel", label: "Cancel", role: "cancel" },
      ],
    });
    if (res.action !== "save") return res.action === "discard";
    if (!this.engine.switchFile(id)) return false;
    this.refresh(true);
    return await this.saveActive() && !this.files().some(f => f.id === id && f.changed);
  }

  async closeWithPrompt(file: OpenFileDto) {
    if (this.leaving || this.promptCount || this.checkingExternal) return;
    this.takeRename();
    if (!(await this.saveBeforeClose(file.id))) return;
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
    const res = await this.prompt({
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

  /**
   * Runs a node's script. Scripts are JavaScript or TypeScript and run in the engine that is
   * part of the Rust core (the app itself runs no code from strings); what a script prints,
   * and any error, go to the log.
   */
  runScript(gnx = "") {
    this.takeRename();
    this.engine.runScript(gnx);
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
  /** The outline the Nav tab's results are from, and how to make them again. */
  private navFile: number | null = null;
  private navAgain: (() => void) | null = null;

  private clearNav() {
    this.navFile = null;
    this.navAgain = null;
    this.navEntries.set([]);
    this.navMessage.set("");
    this.navActiveKey.set(null);
  }

  private navFrom(again: () => void) {
    this.navFile = this.state().files.find((f) => f.active)?.id ?? null;
    this.navAgain = again;
  }

  navSearch(query: string, includeBodies: boolean) {
    const q = query.trim();
    if (!q) {
      this.clearNav();
      return;
    }
    const raw = this.engine.navSearchJson(q, includeBodies, this.navScope());
    const entries = JSON.parse(raw) as NavEntryDto[];
    this.navFrom(() => this.navSearch(query, includeBodies));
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
    this.navFrom(() => this.navList(kind));
    this.navEntries.set(entries);
    const label = kind === "marked" ? "marked" : kind === "changed" ? "changed" : "visited";
    this.navMessage.set(entries.length === 0 ? `No ${label} nodes` : `${entries.length} ${label} node${entries.length === 1 ? "" : "s"}`);
  }

  /**
   * Goes to the node of a result. The outline may have changed since the list was made, so the
   * result names its node (the gnx), not a place: a node that moved is found where it is now,
   * and one that is gone is said to be gone instead of another node being selected in its place.
   */
  navGoTo(entry: NavEntryDto) {
    this.takeRename();
    const again = this.navAgain;
    const found = this.engine.revealNode(entry.pos_id, entry.gnx);
    if (found === "gone") {
      again?.();
      this.navMessage.set(`"${entry.text.trim()}" is no longer in the outline. The list is made again.`);
      return;
    }
    this.navActiveKey.set(entry.key);
    this.refresh();
    const line = entry.kind === "body" && entry.line > 0 ? this.state().selectedBody.split("\n")[entry.line - 1] : undefined;
    // The line of a match in the body is shown while the body still has that much of it.
    if (line !== undefined && line.length >= entry.column + entry.len) {
      this.reveal.set({
        gnx: entry.gnx,
        anchor: { line: entry.line - 1, column: entry.column },
        head: { line: entry.line - 1, column: entry.column + Math.max(entry.len, 1) },
      });
    }
    // The list has places that are no longer right: made again, its other rows are right too.
    if (found === "moved" || (entry.kind === "body" && line === undefined)) {
      again?.();
      this.navActiveKey.set(entry.key);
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
    this.takeRename();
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
    this.takeRename();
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
    this.takeRename();
    if (!this.findText()) return;
    const count = this.engine.replaceAllJson(this.buildSearchOptsJson(), this.changeText());
    this.refresh(true);
    this.findMessage.set(`Replaced ${count}`);
  }

  outlineCloneFind() {
    this.takeRename();
    if (!this.findText().trim()) return;
    const err = this.engine.cloneFindJson(this.buildSearchOptsJson());
    this.refresh();
    this.findMessage.set(err || "Clone-Find created Found node");
  }
}

export const store = new LeoStore();
