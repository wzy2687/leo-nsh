import { Text, View } from "nsh";
import { Button, Menu, MenuItem, Toolbar as BaseToolbar, ToolbarSeparator } from "nsh/base";
import arrowDown from "../../assets/icons/arrow-down.svg";
import arrowLeft from "../../assets/icons/arrow-left.svg";
import arrowRight from "../../assets/icons/arrow-right.svg";
import arrowUp from "../../assets/icons/arrow-up.svg";
import bookmark from "../../assets/icons/bookmark.svg";
import clock from "../../assets/icons/clock.svg";
import clone from "../../assets/icons/clone.svg";
import filePlus from "../../assets/icons/file-plus.svg";
import folderOpen from "../../assets/icons/folder-open.svg";
import keyboard from "../../assets/icons/keyboard.svg";
import panelRight from "../../assets/icons/panel-right.svg";
import play from "../../assets/icons/play.svg";
import plus from "../../assets/icons/plus.svg";
import redo from "../../assets/icons/redo.svg";
import save from "../../assets/icons/save.svg";
import gear from "../../assets/icons/settings.svg";
import trash from "../../assets/icons/trash.svg";
import undo from "../../assets/icons/undo.svg";
import { bindShortcuts, shortcutLabel } from "../shortcuts";
import { displayName, store } from "../store";
import { Icon } from "../ui/Icon";
import { IconButton } from "../ui/IconButton";

function Separator() {
  return <ToolbarSeparator class="mx-1 h-4 w-px bg-border" />;
}

function RecentFilesMenu() {
  return (
    <Menu
      offset={4}
      align="start"
      popupClass="min-w-64 max-w-[560px] rounded-md border border-border bg-popover p-1 shadow-md"
      trigger={
        <Button
          testID="btn-recent"
          accessibilityLabel="Open recent"
          hasPopup
          class="h-7 w-7 items-center justify-center rounded-md transition-colors hover:bg-accent active:bg-accent/60 disabled:opacity-35 focus-visible:outline-2 focus-visible:outline-ring"
        >
          <Icon src={clock} />
        </Button>
      }
    >
      <If when={store.recentFiles().length === 0}>
        <Text class="px-2 py-1.5 text-xs text-muted-foreground">No recent outlines</Text>
      </If>
      <Each of={store.recentFiles()}>
        {(path) => (
          <MenuItem onSelect={() => store.openFile(path())} class="gap-0.5 rounded px-2 py-1.5 hover:bg-accent focus:bg-accent">
            <Text class="text-sm text-popover-foreground">{displayName(path())}</Text>
            <Text style={{ numberOfLines: 1 }} class="text-xs text-muted-foreground">
              {path()}
            </Text>
          </MenuItem>
        )}
      </Each>
    </Menu>
  );
}

export function Toolbar() {
  const idle = () => store.files().length === 0;
  const noNode = () => idle() || store.selectedId() === null;

  bindShortcuts({
    newOutline: () => store.newFile(),
    openOutline: () => void store.openWithDialog(),
    save: () => void store.saveActive(),
    saveAs: () => void store.saveAsWithDialog(),
    closeOutline: () => void store.closeActiveWithPrompt(),
    insertNode: () => store.insertNode(),
    editHeadline: () => store.startRename(),
    cloneNode: () => store.run("clone-node"),
    markNode: () => store.run("toggle-mark"),
    deleteNode: () => store.run("delete-node"),
    cutNode: () => store.run("cut-node"),
    copyNode: () => store.run("copy-node"),
    pasteNode: () => store.run("paste-node"),
    moveUp: () => store.run("move-outline-up"),
    moveDown: () => store.run("move-outline-down"),
    moveLeft: () => store.run("move-outline-left"),
    moveRight: () => store.run("move-outline-right"),
    promote: () => store.run("promote"),
    demote: () => store.run("demote"),
    sortSiblings: () => store.run("sort-siblings"),
    hoist: () => store.run("hoist"),
    dehoist: () => store.run("dehoist"),
    undoOutline: () => store.run("undo"),
    redoOutline: () => store.run("redo"),
    nextVisible: () => store.run("goto-next-visible"),
    previousVisible: () => store.run("goto-prev-visible"),
    contractOrGoLeft: () => store.run("contract-or-go-left"),
    expandOrGoRight: () => store.run("expand-and-go-right"),
    runScript: () => store.runScript(),
    showShortcuts: () => store.shortcutsOpen.set(true),
    showSettings: () => store.settingsOpen.set(true),
  });

  return (
    <BaseToolbar accessibilityLabel="Commands" class="h-10 flex-row items-center gap-0.5 border-b border-border px-2">
      <IconButton testID="btn-new" icon={filePlus} label="New outline" shortcut={shortcutLabel("newOutline")} onPress={() => store.newFile()} />
      <IconButton testID="btn-open" icon={folderOpen} label="Open outline…" shortcut={shortcutLabel("openOutline")} onPress={() => void store.openWithDialog()} />
      <RecentFilesMenu />
      <IconButton testID="btn-save" icon={save} label="Save" shortcut={shortcutLabel("save")} disabled={idle() || !store.changed()} onPress={() => void store.saveActive()} />
      <Separator />
      <IconButton testID="btn-undo" icon={undo} label="Undo" shortcut={shortcutLabel("undoOutline")} disabled={idle() || !store.canUndo()} onPress={() => store.run("undo")} />
      <IconButton testID="btn-redo" icon={redo} label="Redo" shortcut={shortcutLabel("redoOutline")} disabled={idle() || !store.canRedo()} onPress={() => store.run("redo")} />
      <Separator />
      <IconButton testID="btn-insert" icon={plus} label="Insert node" shortcut={shortcutLabel("insertNode")} disabled={idle()} onPress={() => store.insertNode()} />
      <IconButton testID="btn-clone" icon={clone} label="Clone node" shortcut={shortcutLabel("cloneNode")} disabled={noNode()} onPress={() => store.run("clone-node")} />
      <IconButton testID="btn-mark" icon={bookmark} label="Mark or unmark node" shortcut={shortcutLabel("markNode")} disabled={noNode()} onPress={() => store.run("toggle-mark")} />
      <IconButton testID="btn-delete" icon={trash} label="Delete node" shortcut={shortcutLabel("deleteNode")} disabled={noNode()} onPress={() => store.run("delete-node")} />
      <Separator />
      <IconButton testID="btn-up" icon={arrowUp} label="Move node up" shortcut={shortcutLabel("moveUp")} disabled={noNode()} onPress={() => store.run("move-outline-up")} />
      <IconButton testID="btn-down" icon={arrowDown} label="Move node down" shortcut={shortcutLabel("moveDown")} disabled={noNode()} onPress={() => store.run("move-outline-down")} />
      <IconButton testID="btn-left" icon={arrowLeft} label="Move node left" shortcut={shortcutLabel("moveLeft")} disabled={noNode()} onPress={() => store.run("move-outline-left")} />
      <IconButton testID="btn-right" icon={arrowRight} label="Move node right" shortcut={shortcutLabel("moveRight")} disabled={noNode()} onPress={() => store.run("move-outline-right")} />
      <Separator />
      <IconButton testID="btn-run-script" icon={play} label="Run node as script" shortcut={shortcutLabel("runScript")} disabled={noNode()} onPress={() => store.runScript()} />
      <View class="flex-1" />
      <Button
        testID="btn-preview"
        accessibilityLabel={store.previewOpen() ? "Hide preview" : "Show preview"}
        selected={store.previewOpen()}
        onPress={() => store.togglePreview()}
        class="group h-7 flex-row items-center gap-1.5 rounded-md px-2 transition-colors hover:bg-accent selected:bg-accent focus-visible:outline-2 focus-visible:outline-ring"
      >
        <Icon src={panelRight} tone={store.previewOpen() ? "primary" : "default"} />
        <Text class="text-xs font-medium text-foreground group-selected:text-primary">Preview</Text>
      </Button>
      <Separator />
      <IconButton testID="btn-settings" icon={gear} label="Settings" shortcut={shortcutLabel("showSettings")} onPress={() => store.settingsOpen.set(true)} />
      <IconButton testID="btn-shortcuts" icon={keyboard} label="Keyboard shortcuts" shortcut={shortcutLabel("showShortcuts")} onPress={() => store.shortcutsOpen.set(true)} />
    </BaseToolbar>
  );
}
