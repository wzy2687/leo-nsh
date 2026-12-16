import { effect, Scroll, Text, View, type ViewRef } from "nsh";
import { Button, Tab, Tabs } from "nsh/base";
import close from "../../assets/icons/close.svg";
import { displayName, store } from "../store";
import type { OpenFileDto } from "../types";
import { Icon } from "../ui/Icon";

function FileTab(props: { file: OpenFileDto }) {
  const name = () => displayName(props.file.path);
  let tab: ViewRef | undefined;
  // The bar scrolls when there are many outlines: the one that is shown has its tab in sight,
  // also when it was opened just now or chosen from somewhere else (the recent files, a script).
  effect(() => {
    if (props.file.active) tab?.reveal({ horizontal: "nearest", animated: false });
  });
  return (
    <Tab
      ref={tab}
      selected={props.file.active}
      onPress={() => store.switchFile(props.file.id)}
      accessibilityLabel={name()}
      accessibilityDescription={props.file.changed ? "Unsaved changes" : null}
      class="group h-8 flex-row items-center gap-1.5 border-r border-border pl-3 pr-1.5 transition-colors hover:bg-accent/60 selected:bg-background focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring"
    >
      <Text style={{ numberOfLines: 1 }} class="max-w-56 text-xs text-muted-foreground group-selected:font-medium group-selected:text-foreground">
        {name()}
      </Text>
      <View class="h-1.5 w-1.5 rounded-full" classList={{ "bg-primary": props.file.changed }} />
      <Button
        onPress={() => void store.closeWithPrompt(props.file)}
        accessibilityLabel={`Close ${name()}`}
        class="h-5 w-5 items-center justify-center rounded transition-colors hover:bg-accent active:bg-accent/60 focus-visible:outline-2 focus-visible:outline-ring"
      >
        <Icon src={close} size={11} tone="muted" />
      </Button>
    </Tab>
  );
}

export function FileTabs() {
  return (
    <If when={store.files().length > 0}>
      <Scroll horizontal scrollbar={false} class="h-8 border-b border-border bg-muted/40" contentClass="flex-row">
        <Tabs accessibilityLabel="Open outlines" class="h-8 flex-row">
          <Each of={store.files()} key={(file) => file.id}>
            {(file) => <FileTab file={file()} />}
          </Each>
        </Tabs>
      </Scroll>
    </If>
  );
}
