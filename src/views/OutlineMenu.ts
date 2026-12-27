import type { Point } from "nsh";
import { Menu, type MenuItem } from "nsh/desktop";
import { shortcutKeys, type ShortcutName } from "../shortcuts";
import { store } from "../store";
import { focusNavInput } from "./NavView";

const SEPARATOR: MenuItem = { type: "separator" };

function item(label: string, onSelect: () => void, shortcut?: ShortcutName, disabled = false): MenuItem {
  return { label, onSelect, shortcut: shortcut ? shortcutKeys(shortcut) : undefined, disabled };
}

export function showNodeMenu(id: string, at: Point) {
  const node = store.nodes()[id];
  if (!node) return;
  store.select(id);
  const hasChildren = node.has_children;
  const markdown = store.bodyLanguage() === "markdown" || /^@auto-(md|markdown)\b/.test(node.label.trim());
  Menu.popup(
    [
      item("Edit Headline", () => store.startRename(id), "editHeadline"),
      ...(markdown ? [item("Preview Subtree in Browser", () => void store.previewSubtree())] : []),
      item("Preview Subtree as Mind Map", () => void store.previewSubtree("mindmap")),
      ...(store.browserPreviewOpen() ? [item("Stop Browser Preview", () => store.stopBrowserPreview())] : []),
      SEPARATOR,
      item("Insert Node", () => store.insertNode(), "insertNode"),
      item("Insert Child", () => store.insertChildNode()),
      item("Clone Node", () => store.run("clone-node"), "cloneNode"),
      item("Delete Node", () => store.run("delete-node"), "deleteNode"),
      SEPARATOR,
      item("Cut Node", () => store.run("cut-node"), "cutNode"),
      item("Copy Node", () => store.run("copy-node"), "copyNode"),
      item("Paste Node", () => store.run("paste-node"), "pasteNode"),
      item("Paste Node as Clone", () => store.run("paste-retaining-clones")),
      SEPARATOR,
      item(node.is_marked ? "Unmark" : "Mark", () => store.run("toggle-mark"), "markNode"),
      {
        label: "Move",
        submenu: [
          item("Up", () => store.run("move-outline-up"), "moveUp"),
          item("Down", () => store.run("move-outline-down"), "moveDown"),
          item("Left", () => store.run("move-outline-left"), "moveLeft"),
          item("Right", () => store.run("move-outline-right"), "moveRight"),
          SEPARATOR,
          item("Promote Children", () => store.run("promote"), "promote", !hasChildren),
          item("Demote Siblings Below", () => store.run("demote"), "demote"),
        ],
      },
      {
        label: "Sort",
        submenu: [
          item("Children", () => store.run("sort-children"), undefined, !hasChildren),
          item("Siblings", () => store.run("sort-siblings"), "sortSiblings"),
        ],
      },
      item("Hoist Subtree", () => store.run("hoist"), "hoist"),
      item("De-Hoist", () => store.run("dehoist"), "dehoist", store.hoistDepth() === 0),
      SEPARATOR,
      item("Expand All Under Node", () => store.run("expand-all-subheads"), undefined, !hasChildren),
      item("Collapse All", () => store.run("contract-all")),
      SEPARATOR,
      item("Search in This Subtree…", () => {
        store.navScope.set(1);
        store.lowerTab.set("nav");
        focusNavInput();
      }),
      item("Run as Script", () => store.runScript(), "runScript"),
      item("Open URL", () => void store.openNodeUrl(id), "openNodeUrl", !store.extractNodeUrl(id)),
      SEPARATOR,
      item("Write External File", () => store.run("write-selected-at-file"), undefined, !node.is_at_file),
      item("Refresh from Disk…", () => void store.refreshFromDiskWithPrompt(), undefined, !node.is_at_file),
    ],
    at,
  );
}

export function showOutlineMenu(at: Point) {
  Menu.popup(
    [
      item("Insert Node", () => store.insertNode(), "insertNode"),
      item("Paste Node", () => store.run("paste-node"), "pasteNode"),
      SEPARATOR,
      item("Expand All", () => store.run("expand-all")),
      item("Collapse All", () => store.run("contract-all")),
    ],
    at,
  );
}
