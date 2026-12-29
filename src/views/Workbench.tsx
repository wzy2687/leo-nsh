import { View } from "nsh";
import { ResizablePanel, ResizablePanelGroup } from "nsh/base";
import { store } from "../store";
import { BodyPane } from "./BodyPane";
import { ConnectAIWindow } from "./ConnectAIWindow";
import { FileTabs } from "./FileTabs";
import { LowerPane } from "./LowerPane";
import { Minibuffer, StatusBar } from "./Minibuffer";
import { Outline } from "./Outline";
import { PreviewView } from "./PreviewView";
import { ScriptButtons } from "./ScriptButtons";
import { SettingsWindow } from "./SettingsWindow";
import { ShortcutsWindow } from "./ShortcutsWindow";
import { Toolbar } from "./Toolbar";
import { SyncReviewWindow } from "./SyncView";

/** Outline and tools on the left, editor and optional live preview on the right. */
export function Workbench() {
  return (
    <View testID="workbench" class="flex-1 bg-background">
      <Toolbar />
      <FileTabs />
      <ScriptButtons />
      <ResizablePanelGroup class="flex-1" handleClass="bg-border" handleAccessibilityLabel="Resize outline and body">
        <ResizablePanel size={340} minSize={200} fixed>
          <ResizablePanelGroup axis="vertical" class="flex-1" handleClass="bg-border" handleAccessibilityLabel="Resize outline and log">
            <ResizablePanel minSize={120}>
              <Outline />
            </ResizablePanel>
            <ResizablePanel size={250} minSize={100}>
              <LowerPane />
            </ResizablePanel>
          </ResizablePanelGroup>
        </ResizablePanel>
        <ResizablePanel minSize={320}>
          <ResizablePanelGroup class="flex-1" handleClass="bg-border group-hover:bg-primary" handleAccessibilityLabel="Resize editor and preview">
            <ResizablePanel minSize={240}>
              <BodyPane />
            </ResizablePanel>
            <ResizablePanel minSize={240} visible={store.previewOpen()}>
              <If when={store.previewOpen()}>
                <PreviewView />
              </If>
            </ResizablePanel>
          </ResizablePanelGroup>
        </ResizablePanel>
      </ResizablePanelGroup>
      <Minibuffer />
      <StatusBar />
      <ShortcutsWindow />
      <ConnectAIWindow />
      <SettingsWindow />
    <SyncReviewWindow />
    </View>
  );
}
