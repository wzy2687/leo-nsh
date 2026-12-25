import { effect, Scroll, Text, View, type ViewRef } from "nsh";
import { Button, Tab, Tabs } from "nsh/base";
import { Menu } from "nsh/desktop";
import close from "../../assets/icons/close.svg";
import merge from "../../assets/icons/merge-editors.svg";
import split from "../../assets/icons/split-editor.svg";
import type { Side } from "../bodyTabs";
import { store } from "../store";
import { Icon } from "../ui/Icon";
import { IconButton } from "../ui/IconButton";

export function BodyTabBar(props: { side: Side }) {
  const side = props.side;
  const editors = store.bodyTabs;
  const pane = editors.panes[side];
  return (
    <View class="h-8 flex-row items-center border-b border-border bg-muted/40">
      <Scroll horizontal scrollbar={false} class="h-8 flex-1" contentClass="flex-row items-center gap-1 px-1">
        <Tabs accessibilityLabel={side ? "Right node tabs" : "Node tabs"} class="h-8 flex-row items-center gap-1">
          <Each of={pane.tabs()} key={(tab) => tab.gnx}>
            {(tab) => {
              let ref: ViewRef | undefined;
              const selected = () => pane.session()?.tab.gnx === tab().gnx;
              const active = () => selected() && editors.active() === side;
              const title = () => tab().label || "Untitled node";
              effect(() => {
                if (selected()) ref?.reveal({ horizontal: "nearest", animated: false });
              });
              return (
                <Tab
                  ref={ref}
                  testID={`body-tab-${side}`}
                  accessibilityLabel={`Edit node ${title()}`}
                  selected={selected()}
                  onContextMenu={({ pagePosition }) => {
                    const gnx = tab().gnx;
                    Menu.popup([
                      {
                        label: editors.split() ? (side ? "Move to Left Group" : "Move to Right Group") : "Split Right",
                        onSelect: () => editors.move(side, gnx),
                      },
                      { type: "separator" },
                      {
                        label: "Close Tab", disabled: !editors.split() && pane.tabs().length === 1,
                        onSelect: () => editors.close(side, gnx),
                      },
                      {
                        label: "Close Other Tabs", disabled: pane.tabs().length === 1,
                        onSelect: () => editors.keepOnly(side, gnx),
                      },
                    ], pagePosition);
                  }}
                  onPress={() => editors.activate(side, tab().gnx)}
                  class="h-6 flex-row items-center gap-1 rounded-md border pl-2 pr-1 hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring"
                  classList={{
                    "border-primary/50 bg-primary/10": active(),
                    "border-border bg-background": selected() && !active(),
                    "border-transparent": !selected(),
                  }}
                >
                  <Text style={{ numberOfLines: 1 }} class="max-w-40 text-xs"
                    classList={{ "text-muted-foreground": !selected(), "font-medium text-foreground": selected() }}>
                    {title()}
                  </Text>
                  <If when={tab().dirty}>
                    <View class="h-1.5 w-1.5 rounded-full bg-primary" />
                  </If>
                  <If when={editors.split() || pane.tabs().length > 1}>
                    <Button
                      testID={`close-body-tab-${side}`}
                      accessibilityLabel={`Close node tab ${title()}`}
                      onPress={() => editors.close(side, tab().gnx)}
                      class="h-4 w-4 items-center justify-center rounded hover:bg-accent active:bg-accent/60"
                    >
                      <Icon src={close} size={11} tone="muted" />
                    </Button>
                  </If>
                </Tab>
              );
            }}
          </Each>
        </Tabs>
      </Scroll>
      <If when={side === 1 || !editors.split()}>
        <IconButton testID="toggle-editor-split" icon={side ? merge : split}
          label={side ? "Merge Editor Groups" : "Split Editor Right"}
          onPress={() => editors.toggleSplit()} />
      </If>
    </View>
  );
}
