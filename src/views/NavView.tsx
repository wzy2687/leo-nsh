import { cleanup, type InputRef, List, Text, View } from "nsh";
import { Button, Input, Menu, MenuItem } from "nsh/base";
import chevron from "../../assets/icons/chevron-right.svg";
import { shortcutLabel } from "../shortcuts";
import { NAV_SCOPES, store } from "../store";
import type { NavEntryDto } from "../types";
import { Icon } from "../ui/Icon";

const TYPING_PAUSE_MS = 220;

let input: InputRef | undefined;
let wantsFocus = false;

export function focusNavInput() {
  wantsFocus = true;
  requestAnimationFrame(() => {
    if (!wantsFocus || !input) return;
    wantsFocus = false;
    input.focus();
  });
}

function ScopeMenu() {
  return (
    <Menu
      offset={4}
      align="start"
      popupClass="min-w-44 rounded-md border border-border bg-popover p-1 shadow-md"
      trigger={
        <Button
          hasPopup
          accessibilityLabel={`Search in: ${NAV_SCOPES[store.navScope()]}`}
          class="h-6 flex-row items-center gap-1 rounded px-1.5 transition-colors hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring"
        >
          <Text class="text-xs text-muted-foreground">{NAV_SCOPES[store.navScope()]}</Text>
          <View class="rotate-90">
            <Icon src={chevron} size={10} tone="muted" />
          </View>
        </Button>
      }
    >
      <Each of={[...NAV_SCOPES]}>
        {(label, index) => (
          <MenuItem
            checked={store.navScope() === index()}
            onSelect={() => {
              store.navScope.set(index());
              if (store.navText().trim() !== "") store.navSearch(store.navText(), true);
            }}
            class="rounded px-2 py-1.5 hover:bg-accent focus:bg-accent checked:bg-accent/60"
          >
            <Text class="text-sm text-popover-foreground">{label()}</Text>
          </MenuItem>
        )}
      </Each>
    </Menu>
  );
}

function QuickList(props: { label: string; hint: string; onPress: () => void }) {
  return (
    <Button
      onPress={props.onPress}
      accessibilityLabel={props.hint}
      class="h-6 justify-center rounded px-1.5 transition-colors hover:bg-accent active:bg-accent/60 focus-visible:outline-2 focus-visible:outline-ring"
    >
      <Text class="text-xs text-muted-foreground">{props.label}</Text>
    </Button>
  );
}

function NavRow(props: { entry: NavEntryDto }) {
  const kind = () => props.entry.kind;
  return (
    <Button
      testID="nav-row"
      onPress={() => store.navGoTo(props.entry)}
      class="min-h-6 flex-row items-center gap-1.5 rounded px-2 py-0.5 transition-colors hover:bg-accent active:bg-accent/60 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring"
      classList={{ "bg-primary/10": store.navActiveKey() === props.entry.key, "mt-1": kind() === "parent" }}
    >
      <If when={kind() === "headline"}>
        <View class="ml-2 h-2.5 w-3.5 rounded-[2px] border border-muted-foreground" />
      </If>
      <Text
        style={{ numberOfLines: 1 }}
        class="flex-1"
        classList={{
          "text-xs font-medium text-muted-foreground": kind() === "parent",
          "text-sm text-foreground": kind() === "headline" || kind() === "generic",
          "pl-8 font-mono text-xs text-muted-foreground": kind() === "body",
        }}
      >
        {props.entry.text.trim()}
      </Text>
    </Button>
  );
}

export function NavView() {
  let typing: ReturnType<typeof setTimeout> | null = null;
  const idle = () => store.files().length === 0;
  const type = (value: string) => {
    store.navText.set(value);
    if (typing) clearTimeout(typing);
    typing = setTimeout(() => store.navSearch(value, false), TYPING_PAUSE_MS);
  };
  const submit = () => {
    if (typing) clearTimeout(typing);
    store.navSearch(store.navText(), true);
  };
  cleanup(() => {
    if (typing) clearTimeout(typing);
    input = undefined;
  });
  return (
    <View class="flex-1">
      <View class="gap-1 border-b border-border px-2 py-1.5">
        <Input
          ref={input}
          testID="nav-input"
          value={store.navText()}
          onChange={({ value }) => type(value)}
          onSubmit={submit}
          disabled={idle()}
          accessibilityLabel="Nav search"
          placeholder={`Search headlines; Return for bodies too (${shortcutLabel("focusNav") ?? ""})`}
          class="h-7 rounded-md border border-input px-2 text-xs text-foreground focus-visible:border-ring"
        />
        <View class="flex-row items-center">
          <ScopeMenu />
          <View class="flex-1" />
          <QuickList label="Marked" hint="List marked nodes" onPress={() => store.navList("marked")} />
          <QuickList label="Changed" hint="List changed nodes" onPress={() => store.navList("changed")} />
          <QuickList label="History" hint="List visited nodes" onPress={() => store.navList("history")} />
        </View>
      </View>
      {store.navEntries().length === 0 ? (
        <View class="flex-1 items-center justify-center px-4">
          <Text class="text-center text-xs text-muted-foreground">
            {store.navMessage() !== "" ? store.navMessage() : store.navText().trim() === "" ? "Type to search this outline" : "No matches"}
          </Text>
        </View>
      ) : (
        <View class="flex-1">
          <List
            each={store.navEntries()}
            keyExtractor={(entry) => entry.key}
            estimatedItemSize={24}
            accessibilityLabel="Nav results"
            class="flex-1"
            contentClass="p-1"
          >
            {(entry) => <NavRow entry={entry()} />}
          </List>
          <If when={store.navMessage() !== ""}>
            <Text class="border-t border-border px-3 py-1 text-xs text-muted-foreground">{store.navMessage()}</Text>
          </If>
        </View>
      )}
    </View>
  );
}
