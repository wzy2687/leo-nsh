import { View } from "nsh";
import { ResizablePanel, ResizablePanelGroup } from "nsh/base";
import { BodyPane } from "./BodyPane";
import { FileTabs } from "./FileTabs";
import { LowerPane } from "./LowerPane";
import { Minibuffer, StatusBar } from "./Minibuffer";
import { Outline } from "./Outline";
import { ScriptButtons } from "./ScriptButtons";
import { SettingsWindow } from "./SettingsWindow";
import { ShortcutsWindow } from "./ShortcutsWindow";
import { Toolbar } from "./Toolbar";

/** Classic Leo layout: Outline over Log/Nav/Find on the left, full-height Body on the right, Minibuffer & StatusBar below. */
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
          <BodyPane />
        </ResizablePanel>
      </ResizablePanelGroup>
      <Minibuffer />
      <StatusBar />
      <ShortcutsWindow />
      <SettingsWindow />
    </View>
  );
}
