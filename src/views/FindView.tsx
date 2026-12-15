import { cleanup, type InputRef, Text, View } from "nsh";
import { Button, Input, Menu, MenuItem } from "nsh/base";
import chevron from "../../assets/icons/chevron-right.svg";
import { shortcutLabel } from "../shortcuts";
import { FIND_SCOPES, type FindOptionsState, store } from "../store";
import { Icon } from "../ui/Icon";

let input: InputRef | undefined;
let wantsFocus = false;

export function focusFindInput() {
  wantsFocus = true;
  requestAnimationFrame(() => {
    if (!wantsFocus || !input) return;
    wantsFocus = false;
    input.focus();
  });
}

type Flag = Exclude<keyof FindOptionsState, "scope">;

function Option(props: { flag: Flag; label: string }) {
  const on = () => store.findOptions()[props.flag];
  return (
    <Button
      onPress={() => store.findOptions.update((o) => ({ ...o, [props.flag]: !o[props.flag] }))}
      accessibilityLabel={props.label}
      accessibilityDescription={on() ? "On" : "Off"}
      class="h-6 flex-row items-center gap-1.5 rounded px-1.5 transition-colors hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring"
    >
      <View
        class="h-3 w-3 items-center justify-center rounded-sm border border-muted-foreground"
        classList={{ "border-primary bg-primary": on() }}
      />
      <Text class="text-xs" classList={{ "text-foreground": on(), "text-muted-foreground": !on() }}>
        {props.label}
      </Text>
    </Button>
  );
}

function ScopeMenu() {
  const scope = () => FIND_SCOPES[store.findOptions().scope];
  return (
    <Menu
      offset={4}
      align="start"
      popupClass="min-w-44 rounded-md border border-border bg-popover p-1 shadow-md"
      trigger={
        <Button
          hasPopup
          accessibilityLabel={`Find in: ${scope()}`}
          class="h-6 flex-row items-center gap-1 rounded px-1.5 transition-colors hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring"
        >
          <Text class="text-xs text-muted-foreground">{scope()}</Text>
          <View class="rotate-90">
            <Icon src={chevron} size={10} tone="muted" />
          </View>
        </Button>
      }
    >
      <Each of={[...FIND_SCOPES]}>
        {(label, index) => (
          <MenuItem
            checked={store.findOptions().scope === index()}
            onSelect={() => store.findOptions.update((o) => ({ ...o, scope: index() }))}
            class="rounded px-2 py-1.5 hover:bg-accent focus:bg-accent checked:bg-accent/60"
          >
            <Text class="text-sm text-popover-foreground">{label()}</Text>
          </MenuItem>
        )}
      </Each>
    </Menu>
  );
}

function Action(props: { testID?: string; label: string; hint?: string; disabled: boolean; onPress: () => void }) {
  return (
    <Button
      testID={props.testID}
      onPress={props.onPress}
      disabled={props.disabled}
      accessibilityLabel={props.hint ?? props.label}
      class="h-6 items-center justify-center rounded-md border border-border bg-background px-2 transition-colors hover:bg-accent active:bg-accent/60 disabled:opacity-35 focus-visible:outline-2 focus-visible:outline-ring"
    >
      <Text class="text-xs text-foreground">{props.label}</Text>
    </Button>
  );
}

export function FindView() {
  const idle = () => store.files().length === 0;
  const nothing = () => idle() || store.findText() === "";
  const fieldClass = "h-7 rounded-md border border-input px-2 text-xs text-foreground focus-visible:border-ring";
  cleanup(() => {
    input = undefined;
  });
  return (
    <View class="flex-1 gap-1.5 px-2 py-1.5">
      <Input
        ref={input}
        testID="outline-find-input"
        value={store.findText()}
        onChange={({ value }) => {
          store.findText.set(value);
          store.findMessage.set("");
        }}
        onSubmit={() => store.outlineFind("next")}
        disabled={idle()}
        selectTextOnFocus
        accessibilityLabel="Find in outline"
        placeholder={`Find in outline (${shortcutLabel("focusFind") ?? ""})`}
        class={fieldClass}
      />
      <Input
        testID="outline-replace-input"
        value={store.changeText()}
        onChange={({ value }) => store.changeText.set(value)}
        onSubmit={() => store.outlineReplace(true)}
        disabled={idle()}
        accessibilityLabel="Replace in outline with"
        placeholder="Replace with"
        class={fieldClass}
      />
      <View class="flex-row flex-wrap items-center gap-1">
        <Action testID="btn-find-prev" label="Prev" hint={`Find previous (${shortcutLabel("outlineFindPrevious")})`} disabled={nothing()} onPress={() => store.outlineFind("previous")} />
        <Action testID="btn-find-next" label="Next" hint={`Find next (${shortcutLabel("outlineFindNext")})`} disabled={nothing()} onPress={() => store.outlineFind("next")} />
        <Action testID="btn-find-replace" label="Replace" disabled={nothing()} onPress={() => store.outlineReplace(false)} />
        <Action testID="btn-find-replace-next" label="Replace & Find" disabled={nothing()} onPress={() => store.outlineReplace(true)} />
        <Action testID="btn-find-replace-all" label="All" hint="Replace all in outline" disabled={nothing()} onPress={() => store.outlineReplaceAll()} />
        <Action testID="btn-clone-find" label="Clone-Find" hint="Gather live clones of all matches into a Found node" disabled={nothing()} onPress={() => store.outlineCloneFind()} />
      </View>
      <View class="flex-row flex-wrap items-center">
        <Option flag="ignoreCase" label="Ignore case" />
        <Option flag="wholeWord" label="Whole word" />
        <Option flag="regexp" label="Regexp" />
        <Option flag="headlines" label="Headlines" />
        <Option flag="bodies" label="Bodies" />
        <Option flag="markFinds" label="Mark finds" />
        <Option flag="markChanges" label="Mark changes" />
      </View>
      <View class="flex-row items-center">
        <ScopeMenu />
        <View class="flex-1" />
        <Text style={{ numberOfLines: 1 }} class="text-xs text-muted-foreground">
          {store.findMessage()}
        </Text>
      </View>
    </View>
  );
}
