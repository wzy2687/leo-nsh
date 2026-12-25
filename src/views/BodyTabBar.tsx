import { Text, View } from "nsh";
import { Button, type DockTab } from "nsh/base";
import { Menu } from "nsh/desktop";
import close from "../../assets/icons/close.svg";
import merge from "../../assets/icons/merge-editors.svg";
import split from "../../assets/icons/split-editor.svg";
import { store } from "../store";
import { Icon } from "../ui/Icon";
import { IconButton } from "../ui/IconButton";

export function BodyDockTab(props: { tab: DockTab }) {
  const tabs = store.bodyTabs;
  const key = props.tab.panel;
  const pane = tabs.panel(key);
  if (!pane) return <View />;
  const title = () => pane.label() || "Untitled node";
  return (
    <View
      testID={`body-tab-${pane.index()}`}
      accessibilityLabel={`Edit node ${title()}`}
      class="h-6 flex-row items-center gap-1 rounded-md border pl-2 pr-1 hover:bg-accent"
      classList={{
        "border-primary/50 bg-primary/10": tabs.active() === key,
        "border-border bg-background": props.tab.active && tabs.active() !== key,
        "border-transparent": !props.tab.active,
      }}
      onPress={() => tabs.activate(key)}
      onContextMenu={({ pagePosition }) => {
        const index = pane.index();
        Menu.popup([
          { label: "Split Right", onSelect: () => tabs.splitAt(key, "horizontal") },
          { label: "Split Down", onSelect: () => tabs.splitAt(key, "vertical") },
          ...(index > 0 ? [{ label: tabs.groupCount() === 2 ? "Move to Left Group" : "Move to Previous Group", onSelect: () => tabs.move(key, -1) }] : []),
          ...(index + 1 < tabs.groupCount() ? [{ label: tabs.groupCount() === 2 ? "Move to Right Group" : "Move to Next Group", onSelect: () => tabs.move(key, 1) }] : []),
          { label: "Float in New Window", disabled: !props.tab.closable, onSelect: () => tabs.detach(key) },
          { type: "separator" },
          { label: "Close Tab", disabled: !props.tab.closable, onSelect: () => tabs.close(key) },
          { label: "Close Other Tabs", onSelect: () => tabs.close(key, true) },
        ], pagePosition);
      }}
    >
      <Text style={{ numberOfLines: 1 }} class="max-w-40 text-xs"
        classList={{ "text-muted-foreground": !props.tab.active, "font-medium text-foreground": props.tab.active }}>
        {title()}
      </Text>
      <If when={pane.dirty()}>
        <View class="h-1.5 w-1.5 rounded-full bg-primary" />
      </If>
      <If when={props.tab.closable}>
        <Button
          testID={`close-body-tab-${pane.index()}`}
          accessibilityLabel={`Close node tab ${title()}`}
          onPress={() => tabs.close(key)}
          class="h-4 w-4 items-center justify-center rounded hover:bg-accent active:bg-accent/60"
        >
          <Icon src={close} size={11} tone="muted" />
        </Button>
      </If>
    </View>
  );
}

export function BodyDockToolbar(props: { tab: DockTab }) {
  const tabs = store.bodyTabs;
  const last = () => tabs.panel(props.tab.panel)?.index() === tabs.groupCount() - 1;
  return (
    <View class="flex-row items-center">
      <If when={last() && tabs.split()}>
        <IconButton testID="toggle-editor-split" icon={merge} label="Merge Editor Groups" onPress={() => tabs.toggleSplit()} />
      </If>
      <IconButton testID={tabs.split() ? "split-group" : "toggle-editor-split"} icon={split} label="Split Editor Right"
        onPress={() => tabs.splitAt(props.tab.panel, "horizontal")} />
    </View>
  );
}
