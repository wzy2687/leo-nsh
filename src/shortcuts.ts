import { effect, type KeyEvent, keymap, platform, signal } from "nsh";
import { focusedWindow, type WindowRef } from "nsh/desktop";
import { settings } from "./settings";

/**
 * The keyboard shortcuts the app starts with (Leo's where the system allows). The user changes them
 * in Settings, Shortcuts: `keysOf` gives a command's keystrokes as they are now.
 */
export const defaultShortcuts = {
  // Files
  newOutline: ["mod+n"],
  openOutline: ["mod+o"],
  save: ["mod+s"],
  saveAs: ["mod+shift+s"],
  closeOutline: ["mod+w"],

  // Outline editing
  insertNode: ["mod+i"],
  editHeadline: ["ctrl+h", "f2"],
  cloneNode: ["mod+'"],
  markNode: ["ctrl+m"],
  deleteNode: ["ctrl+shift+backspace"],
  cutNode: ["ctrl+shift+x"],
  copyNode: ["ctrl+shift+c"],
  pasteNode: ["ctrl+shift+v"],
  moveUp: ["alt+shift+up", "ctrl+u"],
  moveDown: ["alt+shift+down", "ctrl+d"],
  moveLeft: ["alt+shift+left", "ctrl+l"],
  moveRight: ["alt+shift+right", "ctrl+r"],
  promote: ["ctrl+shift+["],
  demote: ["ctrl+shift+]"],
  sortSiblings: ["alt+shift+a"],
  hoist: ["alt+h"],
  dehoist: ["alt+shift+h"],
  undoOutline: ["ctrl+z"],
  redoOutline: ["ctrl+shift+z"],

  // Outline navigation
  nextVisible: ["alt+down"],
  previousVisible: ["alt+up"],
  contractOrGoLeft: ["alt+left"],
  expandOrGoRight: ["alt+right"],

  // Scripts
  runScript: ["mod+b"],
  openNodeUrl: ["mod+shift+u"],

  // Focus
  toggleActivePane: ["ctrl+t"],
  focusOutline: ["alt+t"],
  focusBody: ["alt+d"],
  focusNav: ["mod+shift+f"],
  focusLog: ["mod+shift+l"],
  focusFind: ["mod+alt+f"],
  focusMinibuffer: ["alt+x"],

  toggleWordWrap: ["alt+z"],

  // In-body find
  findInBody: ["mod+f"],
  findNext: ["mod+g"],
  findPrevious: ["mod+shift+g"],

  // Outline find
  outlineFindNext: ["mod+alt+g"],
  outlineFindPrevious: ["mod+alt+shift+g"],

  // Help and settings
  showShortcuts: ["f1", "mod+shift+/"],
  showSettings: ["mod+,"],
} satisfies Record<string, string[]>;

export type ShortcutName = keyof typeof defaultShortcuts;

export const shortcutNames = Object.keys(defaultShortcuts) as ShortcutName[];

/** The keystrokes of `name` now: the user's, else the defaults. Reactive. */
export function keysOf(name: ShortcutName): string[] {
  return settings.shortcutOverrides()[name] ?? defaultShortcuts[name];
}

/** Whether the user changed the keystrokes of `name`. */
export function isCustomShortcut(name: ShortcutName): boolean {
  return settings.shortcutOverrides()[name] !== undefined;
}

export function activeInEditor(name: ShortcutName, keystroke: string) {
  // The editor consumes Alt+letter combinations before ordinary key bindings.
  const keys = keystroke.split("+");
  return keys.includes("ctrl") || keys.includes("mod") || (name === "toggleWordWrap" && keys.includes("alt"));
}

const handlers: Partial<Record<ShortcutName, () => void>> = {};

/** While the settings window waits for a key, it takes the keystrokes that would run commands. */
type Recorder = (keystroke: string) => void;
let recorder: Recorder | null = null;
const waiting = signal(false);

/** A recorder waits for a key (reactive): the menu bar then gives every key it has to it. */
export function recorderWaits() {
  return waiting();
}

/** Makes `take` the one that gets the keystrokes; returns what ends that, if it still is the one. */
export function setShortcutRecorder(take: Recorder): () => void {
  recorder = take;
  waiting.set(true);
  return () => {
    if (recorder !== take) return;
    recorder = null;
    waiting.set(false);
  };
}

/**
 * The window with the focus when it is not the outline's (Settings, Keyboard Shortcuts), else
 * `null`. The commands are the outline's: with another window in front, a shortcut or a menu
 * item must not change an outline the user is not looking at.
 */
export function windowInFront(): WindowRef | null {
  let front: WindowRef | null = null;
  try {
    front = focusedWindow();
  } catch {
    // No windows here (a phone, a test without them): the commands are the outline's.
  }
  return front && !front.main ? front : null;
}

/** The commands that are not about the outline: they run whichever window has the focus. */
const ANYWHERE: readonly ShortcutName[] = ["showSettings", "showShortcuts"];

export function runsInFront(name: ShortcutName, front: WindowRef | null) {
  return ANYWHERE.includes(name) || (name === "save" && !!front?.id.startsWith("node-"));
}

function fire(name: ShortcutName, keystroke: string | undefined) {
  if (recorder) {
    if (keystroke) recorder(keystroke);
    return;
  }
  const front = windowInFront();
  if (front && !runsInFront(name, front)) {
    // The key that closes an outline closes the window in front, as it does everywhere.
    if (name === "closeOutline") front.close();
    return;
  }
  handlers[name]?.();
}

/** Runs `handler` on the keystrokes of `name`, following them as the user changes them. */
export function bindShortcut(name: ShortcutName, handler: () => void) {
  handlers[name] = handler;
  effect(() => {
    const offs: (() => void)[] = [];
    for (const keystroke of keysOf(name)) {
      try {
        offs.push(keymap.bind(keystroke, () => fire(name, keystroke), activeInEditor(name, keystroke) ? { when: "always" } : undefined));
      } catch {
        // A keystroke that does not read, or one the system keeps: it stays unbound.
      }
    }
    return () => {
      for (const off of offs) off();
    };
  });
}

export function runShortcut(name: ShortcutName) {
  fire(name, keysOf(name)[0]);
}

export function bindShortcuts(map: Partial<Record<ShortcutName, () => void>>) {
  for (const name of Object.keys(map) as ShortcutName[]) {
    bindShortcut(name, map[name]!);
  }
}

export function shortcutKeys(name: ShortcutName): string | undefined {
  return keysOf(name)[0];
}

function label(keystroke: string): string {
  try {
    return keymap.label(keystroke);
  } catch {
    return keystroke;
  }
}

export function shortcutLabel(name: ShortcutName): string | undefined {
  const first: string | undefined = keysOf(name)[0];
  return first === undefined ? undefined : label(first);
}

export function shortcutLabels(name: ShortcutName): string[] {
  return keysOf(name).map(label);
}

export const keystrokeLabel = label;

/** Why `keystroke` cannot be a shortcut, or "" when it can: not a keystroke, or one the system keeps (⌘Q, ⌘H, ⌘M...). */
export function keystrokeProblem(keystroke: string): string {
  try {
    keymap.label(keystroke);
  } catch {
    return `${keystroke} is not a keystroke.`;
  }
  try {
    // Bound and unbound at once: binding is what refuses the keys the system keeps.
    keymap.bind(keystroke, () => {})();
  } catch {
    return `${label(keystroke)} is kept by the system: it cannot be a shortcut.`;
  }
  return "";
}

/** A keystroke with its modifiers in one order, to compare two. */
export function normalKeystroke(keystroke: string): string {
  const parts = keystroke.toLowerCase().split("+").map((p) => p.trim());
  const key = parts.pop() ?? "";
  const alias: Record<string, string> = { cmdorctrl: "mod", command: "cmd", meta: "cmd", super: "cmd", win: "cmd", control: "ctrl", option: "alt", opt: "alt" };
  const apple = platform.os === "macos" || platform.os === "ios";
  const mods = new Set(parts.map((m) => alias[m] ?? m).map((m) => (m === "cmd" && apple ? "mod" : m === "ctrl" && !apple ? "mod" : m)));
  return [...["mod", "cmd", "ctrl", "alt", "shift"].filter((m) => mods.has(m)), key].join("+");
}

/** The commands other than `except` that `keystroke` runs now. */
export function commandsOn(keystroke: string, except?: ShortcutName): ShortcutName[] {
  const wanted = normalKeystroke(keystroke);
  return shortcutNames.filter((name) => name !== except && keysOf(name).some((k) => normalKeystroke(k) === wanted));
}

const NAMED_KEYS: Record<string, string> = {
  Enter: "enter", NumpadEnter: "enter", Escape: "escape", Tab: "tab", Space: "space", " ": "space", Backspace: "backspace",
  Delete: "delete", Insert: "insert", ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right", Home: "home",
  End: "end", PageUp: "pageup", PageDown: "pagedown", Minus: "minus", Equal: "plus", BracketLeft: "[", BracketRight: "]",
  Semicolon: ";", Quote: "'", Comma: ",", Period: ".", Slash: "/", Backslash: "\\", Backquote: "`",
};

/**
 * The keystroke a key press makes, as `keymap` writes one (`"mod+shift+k"`); `null` for a modifier
 * on its own or a key with no name here. The key is named by where it is on the keyboard, so the
 * keystroke is the same on any layout.
 */
export function keystrokeOf(e: KeyEvent): string | null {
  let key: string | undefined;
  const code = e.code;
  if (/^Key[A-Z]$/.test(code)) key = code.slice(3).toLowerCase();
  else if (/^Digit\d$/.test(code)) key = code.slice(5);
  else if (/^F\d{1,2}$/.test(code)) key = code.toLowerCase();
  else if (NAMED_KEYS[code]) key = NAMED_KEYS[code];
  else if (!code) {
    const k = e.key;
    if (NAMED_KEYS[k]) key = NAMED_KEYS[k];
    else if (/^F\d{1,2}$/.test(k)) key = k.toLowerCase();
    else if (k.length === 1) key = k === "+" ? "plus" : k === "-" ? "minus" : k.toLowerCase();
  }
  if (!key) return null;
  const mods: string[] = [];
  const apple = platform.os === "macos" || platform.os === "ios";
  if (apple ? e.modifiers.platform : e.modifiers.control) mods.push("mod");
  if (!apple && e.modifiers.platform) mods.push("cmd");
  if (apple && e.modifiers.control) mods.push("ctrl");
  if (e.modifiers.alt) mods.push("alt");
  if (e.modifiers.shift) mods.push("shift");
  return [...mods, key].join("+");
}

export const shortcutGroups: { title: string; note?: string; items: { name: ShortcutName; does: string }[] }[] = [
  {
    title: "Nodes",
    items: [
      { name: "insertNode", does: "Insert a node" },
      { name: "editHeadline", does: "Edit the headline inline" },
      { name: "cloneNode", does: "Clone the node" },
      { name: "markNode", does: "Mark or unmark" },
      { name: "deleteNode", does: "Delete the node" },
      { name: "cutNode", does: "Cut the node" },
      { name: "copyNode", does: "Copy the node" },
      { name: "pasteNode", does: "Paste a node" },
      { name: "hoist", does: "Hoist selected subtree" },
      { name: "dehoist", does: "De-Hoist outline" },
      { name: "undoOutline", does: "Undo in the outline" },
      { name: "redoOutline", does: "Redo in the outline" },
    ],
  },
  {
    title: "Moving nodes",
    note: "With the caret in the body, Option+Arrows and Control+D stay the editor's.",
    items: [
      { name: "moveUp", does: "Move up" },
      { name: "moveDown", does: "Move down" },
      { name: "moveLeft", does: "Move left (out a level)" },
      { name: "moveRight", does: "Move right (in a level)" },
      { name: "promote", does: "Promote the children" },
      { name: "demote", does: "Demote the siblings below" },
      { name: "sortSiblings", does: "Sort the siblings" },
    ],
  },
  {
    title: "Going around the outline",
    items: [
      { name: "nextVisible", does: "Next visible node" },
      { name: "previousVisible", does: "Previous visible node" },
      { name: "contractOrGoLeft", does: "Collapse, or go to the parent" },
      { name: "expandOrGoRight", does: "Expand, or go to the first child" },
    ],
  },
  {
    title: "Body",
    note: "Copy, cut, paste, undo, comment (⌘/), move lines (⌥↑ ⌥↓) and code-editor keys work in the body; right-click lists them.",
    items: [
      { name: "toggleWordWrap", does: "Toggle word wrap" },
      { name: "findInBody", does: "Find and replace in the body" },
      { name: "findNext", does: "Next match" },
      { name: "findPrevious", does: "Previous match" },
    ],
  },
  {
    title: "Find in the outline",
    items: [
      { name: "focusFind", does: "Open the Find tab" },
      { name: "outlineFindNext", does: "Next match in the outline" },
      { name: "outlineFindPrevious", does: "Previous match in the outline" },
    ],
  },
  {
    title: "Panes",
    items: [
      { name: "toggleActivePane", does: "Toggle focus between Outline and Body" },
      { name: "focusOutline", does: "Outline" },
      { name: "focusBody", does: "Body" },
      { name: "focusNav", does: "Nav search" },
      { name: "focusLog", does: "Log" },
      { name: "focusMinibuffer", does: "Minibuffer" },
    ],
  },
  {
    title: "Files and scripts",
    items: [
      { name: "newOutline", does: "New outline" },
      { name: "openOutline", does: "Open an outline" },
      { name: "save", does: "Save" },
      { name: "saveAs", does: "Save as" },
      { name: "closeOutline", does: "Close the outline" },
      { name: "runScript", does: "Run the node as a script (JavaScript or TypeScript)" },
      { name: "openNodeUrl", does: "Open @url or link in node" },
      { name: "showShortcuts", does: "Show the keyboard shortcuts" },
      { name: "showSettings", does: "Open the settings" },
    ],
  },
];
