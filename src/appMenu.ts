import { effect } from "nsh";
import { Menu, type MenuItem } from "nsh/desktop";
import { activeInEditor, keysOf, recorderWaits, runShortcut, runsInFront, type ShortcutName, windowInFront } from "./shortcuts";
import { displayName, store } from "./store";

const separator: MenuItem = { type: "separator" };

/** Another window than the outline's has the focus: the outline's commands are off (as read by `build`). */
let away = false;
/** The settings wait for a key to record: every command's key must reach them (as read by `build`). */
let recording = false;

function command(label: string, name: ShortcutName, disabled = false): MenuItem {
  const keys: string | undefined = keysOf(name)[0];
  const when = keys && activeInEditor(name, keys) ? "always" : "auto";
  const onSelect = () => runShortcut(name);
  // While a key is recorded every item is on: a dimmed item keeps its key to itself, and the
  // key of a command that cannot run just now (Save, with nothing to save) could not be taken.
  // `runShortcut` hands the key to the recorder instead of running the command.
  if (recording) return { label, shortcut: keys, when, onSelect };
  // With another window in front the outline's commands are dimmed, and have no key.
  if (away && !runsInFront(name, windowInFront())) return { label, disabled: true };
  return { label, shortcut: keys, when, disabled, onSelect };
}

function leo(label: string, action: string, disabled = false): MenuItem {
  return { label, disabled, onSelect: () => store.run(action) };
}

export function wordWrapMenuItem(): MenuItem {
  const source = store.bodyWrapSource();
  const label = source ? `Word Wrap (${source})` : "Word Wrap";
  return {
    ...command(label, "toggleWordWrap", !store.selectedId() || !!source),
    checked: store.bodyWrap(),
  };
}

function build(): MenuItem[] {
  // The menu is about the window in front: with Settings or Keyboard Shortcuts there, the
  // outline's commands are dimmed and the key that closes an outline closes that window.
  const front = windowInFront();
  recording = recorderWaits();
  away = front !== null;
  const idle = away || store.files().length === 0;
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
          disabled: away || store.recentFiles().length === 0,
          submenu: store.recentFiles().map(
            (path): MenuItem => ({ label: displayName(path), onSelect: () => store.openFile(path) }),
          ),
        },
        separator,
        command("Save", "save", !store.changed()),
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
        front
          ? { label: "Close Window", shortcut: keysOf("closeOutline")[0], when: "always", onSelect: () => runShortcut("closeOutline") }
          : command("Close Outline", "closeOutline", idle),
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
        store.aiConnected()
          ? { label: "Disconnect AI", onSelect: () => store.disconnectAI() }
          : { label: "Connect AI to This Outline", disabled: idle, onSelect: () => store.connectAI() },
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
        wordWrapMenuItem(),
        {
          label: store.bodyTabs.split() ? "Merge Editor Groups" : "Split Editor Right",
          disabled: noNode,
          onSelect: () => store.bodyTabs.toggleSplit(),
        },
        {
          label: "Preview",
          checked: store.previewOpen(),
          disabled: away,
          onSelect: () => store.togglePreview(),
        },
        separator,
        { ...command("Log", "focusLog"), checked: tab === "log" },
        { ...command("Nav", "focusNav"), checked: tab === "nav" },
        { ...command("Find", "focusFind"), checked: tab === "find" },
        separator,
        { role: "toggleFullScreen" },
      ],
    },
    { label: "Window", submenu: [{ role: "minimize" }, { role: "zoom" }] },
    {
      label: "Help",
      submenu: [
        leo("Markdown Examples (md-ex.leo)", "open-md-examples", away),
        separator,
        command("Keyboard Shortcuts", "showShortcuts"),
        command("Settings…", "showSettings"),
      ],
    },
  ];
}

export function installAppMenu() {
  if (!Menu.setApplicationMenu) return;
  effect(() => Menu.setApplicationMenu(build()));
}
