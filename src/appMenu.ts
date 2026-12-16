import { effect } from "nsh";
import { Menu, type MenuItem } from "nsh/desktop";
import { keysOf, runShortcut, type ShortcutName } from "./shortcuts";
import { displayName, store } from "./store";

const separator: MenuItem = { type: "separator" };

function command(label: string, name: ShortcutName, disabled = false): MenuItem {
  const keys: string | undefined = keysOf(name)[0];
  const when = keys && /(^|\+)(ctrl|mod)(\+|$)/.test(keys) ? "always" : "auto";
  return { label, shortcut: keys, when, disabled, onSelect: () => runShortcut(name) };
}

function leo(label: string, action: string, disabled = false): MenuItem {
  return { label, disabled, onSelect: () => store.run(action) };
}

function build(): MenuItem[] {
  const idle = store.files().length === 0;
  const noNode = idle || store.selectedId() === null;
  const tab = store.lowerTab();
  return [
    {
      label: "LeoNSH",
      submenu: [
        { role: "about" },
        separator,
        command("Settings…", "showSettings"),
        separator,
        { role: "hide" },
        { role: "hideOthers" },
        { role: "showAll" },
        separator,
        { role: "quit" },
      ],
    },
    {
      label: "File",
      submenu: [
        command("New Outline", "newOutline", false),
        command("Open…", "openOutline", false),
        {
          label: "Open Recent",
          disabled: store.recentFiles().length === 0,
          submenu: store.recentFiles().map(
            (path): MenuItem => ({ label: displayName(path), onSelect: () => store.openFile(path) }),
          ),
        },
        separator,
        command("Save", "save", idle || !store.changed()),
        command("Save As…", "saveAs", idle),
        leo("Revert to Saved", "revert", idle),
        separator,
        leo("Write Selected @file", "write-selected-at-file", idle || !store.canRefreshFromDisk()),
        leo("Write All @file Nodes", "write-at-file-nodes", idle),
        {
          label: "Refresh Node from Disk…",
          disabled: idle || !store.canRefreshFromDisk(),
          onSelect: () => void store.refreshFromDiskWithPrompt(),
        },
        separator,
        command("Close Outline", "closeOutline", idle),
      ],
    },
    {
      label: "Edit",
      submenu: [
        { role: "undo" },
        { role: "redo" },
        separator,
        { role: "cut" },
        { role: "copy" },
        { role: "paste" },
        { role: "selectAll" },
        separator,
        command("Find in Body…", "findInBody", noNode),
        command("Find Next in Body", "findNext", noNode),
        command("Find Previous in Body", "findPrevious", noNode),
        separator,
        command("Find in Outline…", "focusFind", idle),
        command("Find Next in Outline", "outlineFindNext", idle),
        command("Find Previous in Outline", "outlineFindPrevious", idle),
      ],
    },
    {
      label: "Outline",
      submenu: [
        command("Undo", "undoOutline", idle || !store.canUndo()),
        command("Redo", "redoOutline", idle || !store.canRedo()),
        separator,
        command("Insert Node", "insertNode", idle),
        { label: "Insert Child", disabled: noNode, onSelect: () => store.insertChildNode() },
        command("Clone Node", "cloneNode", noNode),
        command("Delete Node", "deleteNode", noNode),
        separator,
        command("Edit Headline", "editHeadline", noNode),
        command("Mark or Unmark", "markNode", noNode),
        separator,
        command("Cut Node", "cutNode", noNode),
        command("Copy Node", "copyNode", noNode),
        command("Paste Node", "pasteNode", idle),
        leo("Paste Node as Clone", "paste-retaining-clones", idle),
        separator,
        {
          label: "Move",
          submenu: [
            command("Up", "moveUp", noNode),
            command("Down", "moveDown", noNode),
            command("Left", "moveLeft", noNode),
            command("Right", "moveRight", noNode),
            separator,
            command("Promote Children", "promote", noNode),
            command("Demote Siblings Below", "demote", noNode),
          ],
        },
        {
          label: "Sort",
          submenu: [
            command("Siblings", "sortSiblings", noNode),
            leo("Children", "sort-children", noNode),
          ],
        },
        {
          label: "Hoist",
          submenu: [
            command("Hoist Subtree", "hoist", noNode),
            command("De-Hoist", "dehoist", idle || store.hoistDepth() === 0),
          ],
        },
        {
          label: "Expand and Collapse",
          submenu: [
            leo("Expand All", "expand-all", idle),
            leo("Expand All Under Node", "expand-all-subheads", noNode),
            leo("Collapse All", "contract-all", idle),
            leo("Collapse All Other Nodes", "contract-all-other-nodes", noNode),
            separator,
            leo("Expand to Level 1", "expand-to-level-1", idle),
            leo("Expand to Level 2", "expand-to-level-2", idle),
            leo("Expand to Level 3", "expand-to-level-3", idle),
          ],
        },
        {
          label: "Go To",
          submenu: [
            command("Next Visible Node", "nextVisible", noNode),
            command("Previous Visible Node", "previousVisible", noNode),
            command("Parent, or Collapse", "contractOrGoLeft", noNode),
            command("First Child, or Expand", "expandOrGoRight", noNode),
            separator,
            leo("Next Marked Node", "goto-next-marked", idle),
            leo("Next Changed Node", "goto-next-changed", idle),
            leo("Next Clone", "goto-next-clone", noNode),
            separator,
            leo("First Node", "goto-first-node", idle),
            leo("Last Node", "goto-last-node", idle),
          ],
        },
        {
          label: "Marks",
          submenu: [
            leo("Mark Subheads", "mark-subheads", noNode),
            leo("Mark Changed Items", "mark-changed-items", idle),
            leo("Unmark All", "unmark-all", idle),
          ],
        },
      ],
    },
    {
      label: "Run",
      submenu: [
        command("Run Node as Script", "runScript", noNode),
        command("Open @url / Link", "openNodeUrl", noNode || !store.extractNodeUrl()),
        leo("Make Script Button from Node", "script-button", noNode),
        separator,
        command("Minibuffer", "focusMinibuffer", false),
      ],
    },
    {
      label: "View",
      submenu: [
        command("Toggle Outline / Body Focus", "toggleActivePane"),
        command("Outline", "focusOutline"),
        command("Body", "focusBody"),
        separator,
        { ...command("Log", "focusLog"), checked: tab === "log" },
        { ...command("Nav", "focusNav"), checked: tab === "nav" },
        { ...command("Find", "focusFind"), checked: tab === "find" },
        {
          label: "Composed Preview",
          checked: tab === "preview",
          onSelect: () => {
            store.lowerTab.set("preview");
            store.composedPreview.set(store.engine.composeScript(""));
          },
        },
        separator,
        { role: "toggleFullScreen" },
      ],
    },
    { label: "Window", submenu: [{ role: "minimize" }, { role: "zoom" }] },
    { label: "Help", submenu: [command("Keyboard Shortcuts", "showShortcuts"), command("Settings…", "showSettings")] },
  ];
}

export function installAppMenu() {
  if (!Menu.setApplicationMenu) return;
  effect(() => Menu.setApplicationMenu(build()));
}
