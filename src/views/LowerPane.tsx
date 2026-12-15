import { Text, View } from "nsh";
import { Editor, Tab, Tabs } from "nsh/base";
import { bindShortcuts, shortcutLabel, type ShortcutName } from "../shortcuts";
import { store } from "../store";
import { FindView, focusFindInput } from "./FindView";
import { LogView } from "./LogView";
import { focusNavInput, NavView } from "./NavView";

function PaneTab(props: {
  testID: string;
  value: "log" | "nav" | "find" | "preview";
  label: string;
  shortcut?: ShortcutName;
}) {
  return (
    <Tab
      testID={props.testID}
      selected={store.lowerTab() === props.value}
      onPress={() => {
        store.lowerTab.set(props.value);
        if (props.value === "preview") {
          store.composedPreview.set(store.engine.composeScript(""));
        }
      }}
      accessibilityLabel={props.label}
      accessibilityDescription={props.shortcut ? shortcutLabel(props.shortcut) : null}
      class="group h-7 justify-center px-3 transition-colors hover:bg-accent/60 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring"
    >
      <Text class="text-xs font-medium text-muted-foreground group-selected:text-foreground">{props.label}</Text>
    </Tab>
  );
}

export function LowerPane() {
  bindShortcuts({
    focusLog: () => store.lowerTab.set("log"),
    focusNav: () => {
      store.lowerTab.set("nav");
      focusNavInput();
    },
    focusFind: () => {
      store.lowerTab.set("find");
      focusFindInput();
    },
    outlineFindNext: () => store.outlineFind("next"),
    outlineFindPrevious: () => store.outlineFind("previous"),
  });

  return (
    <View class="flex-1">
      <Tabs
        accessibilityLabel="Log, Nav and Find"
        class="h-7 flex-row border-b border-border bg-muted/40"
        indicatorClass="bottom-0 h-0.5 bg-primary"
      >
        <PaneTab testID="tab-log" value="log" label="Log" shortcut="focusLog" />
        <PaneTab testID="tab-nav" value="nav" label="Nav" shortcut="focusNav" />
        <PaneTab testID="tab-find" value="find" label="Find" shortcut="focusFind" />
        <PaneTab testID="tab-preview" value="preview" label="Preview" />
      </Tabs>
      {store.lowerTab() === "log" ? (
        <LogView />
      ) : store.lowerTab() === "nav" ? (
        <NavView />
      ) : store.lowerTab() === "find" ? (
        <FindView />
      ) : (
        <Editor
          class="flex-1"
          readOnly
          value={store.composedPreview()}
          language={store.bodyLanguage()}
          lineNumbers
          classes={{ gutter: "border-r border-border bg-muted pl-2 pr-2", content: "pl-2" }}
        />
      )}
    </View>
  );
}
