import { keymap } from "nsh";

/** Central keyboard shortcut registry (Leo defaults where OS allows). */
export const shortcuts = {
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

  // In-body find
  findInBody: ["mod+f"],
  findNext: ["mod+g"],
  findPrevious: ["mod+shift+g"],

  // Outline find
  outlineFindNext: ["mod+alt+g"],
  outlineFindPrevious: ["mod+alt+shift+g"],

  // Help
  showShortcuts: ["f1", "mod+shift+/"],
} satisfies Record<string, string[]>;

export type ShortcutName = keyof typeof shortcuts;

function everywhere(keystroke: string) {
  const keys = keystroke.split("+");
  return keys.includes("ctrl") || keys.includes("mod");
}

const handlers: Partial<Record<ShortcutName, () => void>> = {};

export function bindShortcut(name: ShortcutName, handler: () => void) {
  handlers[name] = handler;
  for (const keystroke of shortcuts[name]) {
    keymap.bind(keystroke, handler, everywhere(keystroke) ? { when: "always" } : undefined);
  }
}

export function runShortcut(name: ShortcutName) {
  handlers[name]?.();
}

export function bindShortcuts(map: Partial<Record<ShortcutName, () => void>>) {
  for (const name of Object.keys(map) as ShortcutName[]) {
    bindShortcut(name, map[name]!);
  }
}

export function shortcutKeys(name: ShortcutName): string | undefined {
  return shortcuts[name][0];
}

export function shortcutLabel(name: ShortcutName): string | undefined {
  const first: string | undefined = shortcuts[name][0];
  return first === undefined ? undefined : keymap.label(first);
}

export function shortcutLabels(name: ShortcutName): string[] {
  return shortcuts[name].map((keystroke) => keymap.label(keystroke));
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
      { name: "focusFind", does: "Find and replace in the outline" },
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
      { name: "runScript", does: "Run the node as a Python/JS script" },
      { name: "openNodeUrl", does: "Open @url or link in node" },
      { name: "showShortcuts", does: "Show this window" },
    ],
  },
];
