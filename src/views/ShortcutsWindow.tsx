import { Scroll, Text, View } from "nsh";
import { Button } from "nsh/base";
import { Window } from "nsh/desktop";
import { shortcutGroups, shortcutLabels } from "../shortcuts";
import { store } from "../store";
import { showSettings } from "./SettingsWindow";

function Keys(props: { label: string }) {
  return (
    <View class="rounded border border-border bg-muted px-1.5 py-0.5">
      <Text class="font-mono text-xs text-foreground">{props.label}</Text>
    </View>
  );
}

export function ShortcutsWindow() {
  return (
    <Window
      id="shortcuts"
      title="Keyboard Shortcuts"
      parent="main"
      open={store.shortcutsOpen()}
      onOpenChange={({ open }) => store.shortcutsOpen.set(open)}
      defaultSize={{ width: 440, height: 640 }}
      minSize={{ width: 340, height: 280 }}
      minimizable={false}
      maximizable={false}
      closeOnEscape
      restoreBounds
    >
      <Scroll class="flex-1 bg-background" contentClass="gap-5 p-4">
        <Each of={shortcutGroups}>
          {(group) => (
            <View class="gap-1">
              <Text role="header" class="text-xs font-medium text-muted-foreground">
                {group().title}
              </Text>
              <View class="rounded-md border border-border">
                <Each of={group().items}>
                  {(item, index) => (
                    <View class="min-h-8 flex-row items-center gap-3 px-3 py-1" classList={{ "border-t border-border": index() > 0 }}>
                      <Text class="flex-1 text-sm text-foreground">{item().does}</Text>
                      <View class="flex-row flex-wrap justify-end gap-1.5">
                        <Each of={shortcutLabels(item().name)}>{(label) => <Keys label={label()} />}</Each>
                        <If when={shortcutLabels(item().name).length === 0}>
                          <Text class="text-xs text-muted-foreground">None</Text>
                        </If>
                      </View>
                    </View>
                  )}
                </Each>
              </View>
              <If when={!!group().note}>
                <Text class="px-1 text-xs text-muted-foreground">{group().note}</Text>
              </If>
            </View>
          )}
        </Each>
        <Button
          testID="btn-change-shortcuts"
          onPress={() => showSettings("shortcuts")}
          class="h-7 items-center justify-center self-start rounded-md border border-border bg-background px-2.5 hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring"
        >
          <Text class="text-xs text-foreground">Change shortcuts…</Text>
        </Button>
      </Scroll>
    </Window>
  );
}
