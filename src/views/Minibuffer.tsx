import { cleanup, type InputRef, keymap, signal, Text, View } from "nsh";
import { Button, Input } from "nsh/base";
import { bindShortcut, shortcutLabel } from "../shortcuts";
import { store } from "../store";
import type { LeoCommandDto } from "../types";

const SHOWN = 8;

export function Minibuffer() {
  const text = signal("");
  const picked = signal(-1);
  const focused = signal(false);
  let recalled = -1;
  let input: InputRef | undefined;
  let unbind: (() => void)[] = [];
  bindShortcut("focusMinibuffer", () => input?.focus());

  const matches = () => {
    const typed = text().trim().toLowerCase();
    if (!focused() || typed === "" || typed.includes(" ")) return [];
    const starts: LeoCommandDto[] = [];
    const contains: LeoCommandDto[] = [];
    for (const cmd of store.allCommands()) {
      const at = cmd.name.indexOf(typed);
      if (at === 0) starts.push(cmd);
      else if (at > 0) contains.push(cmd);
    }
    const all = [...starts, ...contains];
    return all.length === 1 && all[0].name === typed ? [] : all;
  };

  const first = () => Math.max(0, Math.min(picked() - SHOWN + 1, matches().length - SHOWN));
  const shown = () => matches().slice(first(), first() + SHOWN);

  const set = (value: string) => {
    text.set(value);
    picked.set(-1);
    requestAnimationFrame(() => input?.setSelection(value.length));
  };

  const move = (by: number) => {
    const list = matches();
    if (list.length > 0) {
      picked.set((Math.max(picked(), by > 0 ? -1 : 0) + by + list.length) % list.length);
      return;
    }
    const history = store.commandHistory();
    if (text() !== "" && recalled === -1) return;
    recalled = Math.max(-1, Math.min(recalled - by, history.length - 1));
    set(recalled === -1 ? "" : history[recalled]);
  };

  const complete = () => {
    const list = matches();
    if (list.length > 0) set(list[Math.max(picked(), 0)].name);
  };

  const submit = () => {
    const list = matches();
    store.runMinibufferCommand(picked() >= 0 && list[picked()] ? list[picked()].name : text());
    recalled = -1;
    set("");
  };

  const onFocus = () => {
    focused.set(true);
    const always = { when: "always", overFocused: true, repeat: true } as const;
    unbind = [
      keymap.bind("down", () => move(1), always),
      keymap.bind("up", () => move(-1), always),
      keymap.bind("tab", complete, always),
      keymap.bind("escape", () => (matches().length > 0 || text() !== "" ? set("") : input?.blur()), always),
    ];
  };

  const onBlur = () => {
    focused.set(false);
    for (const remove of unbind) remove();
    unbind = [];
  };

  cleanup(onBlur);

  return (
    <View class="h-9 flex-row items-center gap-2 border-t border-border px-3">
      <Text class="text-xs font-medium text-muted-foreground">Minibuffer</Text>
      <View class="flex-1">
        <If when={shown().length > 0}>
          <View accessibilityLabel="Commands" class="absolute bottom-8 left-0 right-0 z-10 rounded-md border border-border bg-popover p-1 shadow-md">
            <Each of={shown()} key={(cmd) => cmd.name}>
              {(cmd, index) => (
                <Button
                  onPress={() => {
                    store.runMinibufferCommand(cmd().name);
                    set("");
                  }}
                  accessibilityLabel={`Command ${cmd().name}`}
                  class="h-6 flex-row items-center gap-3 rounded px-2 hover:bg-accent"
                  classList={{ "bg-accent": first() + index() === Math.max(picked(), 0) }}
                >
                  <Text class="font-mono text-xs text-popover-foreground">{cmd().name}</Text>
                  <Text style={{ numberOfLines: 1 }} class="min-w-0 flex-1 text-xs text-muted-foreground">
                    {cmd().does}
                  </Text>
                </Button>
              )}
            </Each>
            <If when={matches().length > SHOWN}>
              <Text class="px-2 pt-0.5 text-xs text-muted-foreground">{`${matches().length} commands · Tab completes, Return runs`}</Text>
            </If>
          </View>
        </If>
        <Input
          ref={input}
          testID="minibuffer-input"
          value={text()}
          onChange={({ value }) => {
            text.set(value);
            picked.set(-1);
            recalled = -1;
          }}
          onSubmit={submit}
          onFocus={onFocus}
          onBlur={onBlur}
          accessibilityLabel="Minibuffer"
          placeholder={`Leo command, such as sort-siblings (${shortcutLabel("focusMinibuffer") ?? "⌥X"})`}
          class="h-7 rounded-md border border-input px-2 font-mono text-xs text-foreground focus-visible:border-ring"
        />
      </View>
    </View>
  );
}

export function StatusBar() {
  return (
    <View class="h-6 flex-row items-center gap-2 border-t border-border bg-muted/40 px-3">
      <View testID="status-dot" class="h-2 w-2 rounded-full bg-primary" />
      <Text style={{ numberOfLines: 1 }} class="text-xs text-muted-foreground">
        Rust Core
      </Text>
      <If when={store.aiConnected() || store.aiAutomatic()}>
        <Button testID="disconnect-ai" accessibilityLabel="Disconnect AI"
          onPress={() => store.disconnectAI()} class="rounded px-1.5 text-xs text-primary hover:bg-accent">
          Disconnect AI
        </Button>
      </If>
      <If when={store.browserPreviewOpen()}>
        <Button testID="stop-browser-preview" accessibilityLabel="Stop Browser Preview"
          onPress={() => store.stopBrowserPreview()} class="rounded px-1.5 text-xs text-primary hover:bg-accent">
          Stop Browser Preview
        </Button>
      </If>
      <Text style={{ numberOfLines: 1 }} class="min-w-0 flex-1 text-xs text-foreground">
        {store.selectedPath()}
      </Text>
      <If when={store.bodyCaret() !== null && store.selectedId() !== null}>
        <Text class="text-xs text-muted-foreground">
          {store.bodyCaret()!.carets > 1
            ? `${store.bodyCaret()!.carets} carets`
            : `Ln ${store.bodyCaret()!.line}, Col ${store.bodyCaret()!.column}`}
        </Text>
        <Text class="text-xs text-muted-foreground">
          {store.bodyTabWidth() > 0 ? `Tabs: ${store.bodyTabWidth()}` : `Spaces: ${-store.bodyTabWidth()}`}
        </Text>
        <Text class="text-xs text-muted-foreground">
          {store.bodyLanguage() ?? "plain text"}
        </Text>
      </If>
      <Text style={{ numberOfLines: 1 }} class="text-xs text-muted-foreground">
        {store.fileName()}
      </Text>
      <If when={store.changed()}>
        <Text class="text-xs font-medium text-foreground">Modified</Text>
      </If>
    </View>
  );
}
