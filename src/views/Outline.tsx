import { cleanup, effect, Image, keymap, type Point, signal, Text, View, type ViewRef } from "nsh";
import { Button, Input, Menu, MenuItem, Tree, type TreeEntry, type TreeRef } from "nsh/base";
import bodyMark from "../../assets/icons/body-mark.svg";
import chevron from "../../assets/icons/chevron-right.svg";
import cloneIcon from "../../assets/icons/clone.svg";
import cloneMark from "../../assets/icons/clone-mark.svg";
import { settings } from "../settings";
import { bindShortcut } from "../shortcuts";
import { store } from "../store";
import { Icon } from "../ui/Icon";
import { showNodeMenu, showOutlineMenu } from "./OutlineMenu";

const rowViews = new Map<string, ViewRef>();

async function rowAt(point: Point) {
  const frames = await Promise.all([...rowViews].map(async ([id, view]) => ({ id, frame: await view.measure() })));
  for (const { id, frame } of frames) {
    if (frame && point.y >= frame.pagePosition.y && point.y < frame.pagePosition.y + frame.bounds.size.height) {
      return id;
    }
  }
  return null;
}

function HeadlineEditor(props: { id: string; headline: string }) {
  const draft = signal(props.headline);
  // Windows can place the caret at the end when it installs the initial value
  // after autofocus. Apply the range with that value, once per editor.
  const initialSelection = { start: 0, end: props.headline.length };
  // The store takes what is typed before it does anything else to the outline.
  const read = () => draft();
  store.renameDraft = read;
  cleanup(() => {
    if (store.renameDraft === read) store.renameDraft = null;
  });
  keymap.bind("escape", () => store.endRename(props.id, null, true), { when: "always" });
  return (
    <Input
      testID="inline-headline-input"
      autoFocus
      selectTextOnFocus
      value={draft()}
      selectedRange={initialSelection}
      onChange={({ value }) => draft.set(value)}
      onSubmit={() => store.endRename(props.id, draft(), true)}
      onBlur={() => store.endRename(props.id, draft())}
      accessibilityLabel="Edit headline"
      class="h-6 flex-1 rounded border border-ring bg-background px-1 text-sm text-foreground"
    />
  );
}

function OutlineRow(props: { entry: TreeEntry }) {
  const node = () => store.nodes()[props.entry.id];
  cleanup(() => rowViews.delete(props.entry.id));
  return (
    <View
      ref={(view: ViewRef) => rowViews.set(props.entry.id, view)}
      class="flex-1 flex-row items-center gap-1.5 pr-2"
      style={{ height: settings.num("outline_row_height"), paddingLeft: 6 + props.entry.depth * settings.num("outline_indent") }}
    >
      <View class="h-3.5 w-3.5 items-center justify-center transition-transform group-aria-expanded:rotate-90">
        <If when={node()?.has_children === true}>
          <Icon src={chevron} size={12} tone="muted" />
        </If>
      </View>
      <If when={settings.bool("outline_show_icons")}>
        <View
          class="h-3 w-5 flex-row items-center rounded-[2px] border"
          classList={{
            "border-destructive": node()?.is_marked === true,
            "border-muted-foreground": node()?.is_marked !== true,
          }}
        >
          <If when={node()?.is_clone === true}>
            <Image testID="outline-clone" accessibilityLabel="Cloned node" src={cloneMark} class="ml-px h-2 w-2" />
          </If>
          <If when={node()?.has_body === true}>
            <Image testID="outline-body" src={bodyMark} class="ml-auto mr-px h-2 w-2" />
          </If>
        </View>
      </If>
      {store.editingId() === props.entry.id ? (
        <HeadlineEditor id={props.entry.id} headline={node()?.label ?? props.entry.label} />
      ) : (
        <Text
          style={{ numberOfLines: 1, fontSize: settings.num("outline_font_size") }}
          class="flex-1 text-foreground"
          classList={{ "text-destructive": !settings.bool("outline_show_icons") && node()?.is_marked === true }}
        >
          {node()?.label ?? props.entry.label}
        </Text>
      )}
      <If when={!settings.bool("outline_show_icons") && node()?.is_clone === true}>
        <Icon src={cloneIcon} size={12} tone="primary" />
      </If>
    </View>
  );
}

export function Outline() {
  let tree: TreeRef | undefined;
  bindShortcut("focusOutline", () => {
    store.activePane.set("outline");
    tree?.focus();
  });
  bindShortcut("toggleActivePane", () => store.toggleActivePane());
  bindShortcut("openNodeUrl", () => void store.openNodeUrl());

  let pickedHere: string | null = null;
  const pick = (id: string) => {
    pickedHere = id;
    store.select(id);
  };

  let lastReveal = store.outlineRevealRequests();
  effect(() => {
    const id = store.selectedId();
    const reveal = store.outlineRevealRequests();
    if (id !== null && (id !== pickedHere || reveal !== lastReveal)) {
      // Let the controlled items and expanded paths reach Tree first. A
      // browser selection must not depend on the editor getting another frame.
      queueMicrotask(() => {
        if (store.selectedId() === id && store.outlineRevealRequests() === reveal) tree?.revealItem(id);
      });
    }
    lastReveal = reveal;
    pickedHere = null;
  });

  let handled = store.outlineFocusRequests();
  effect(() => {
    const req = store.outlineFocusRequests();
    if (req === handled) return;
    handled = req;
    requestAnimationFrame(() => {
      // A new headline editor may already have taken focus since the last rename.
      if (store.editingId() === null && store.outlineFocusRequests() === req) tree?.focus();
    });
  });

  return (
    <View class="flex-1">
      <If when={store.chapters().length > 0}>
        <View class="h-7 flex-row items-center justify-between border-b border-border bg-muted/40 px-2">
          <Text class="text-xs text-muted-foreground">Chapter</Text>
          <Menu
            offset={4}
            align="end"
            popupClass="min-w-40 rounded-md border border-border bg-popover p-1 shadow-md"
            trigger={
              <Button
                hasPopup
                testID="btn-chapter-switcher"
                class="h-5 flex-row items-center gap-1 rounded border border-border bg-background px-2 text-xs text-foreground hover:bg-accent"
              >
                <Text class="text-xs text-foreground">{store.activeChapter()}</Text>
                <View class="rotate-90">
                  <Icon src={chevron} size={10} tone="muted" />
                </View>
              </Button>
            }
          >
            <MenuItem
              checked={store.activeChapter() === "main"}
              onSelect={() => store.run("chapter-select main")}
              class="rounded px-2 py-1 text-xs hover:bg-accent"
            >
              <Text class="text-xs text-popover-foreground">main</Text>
            </MenuItem>
            <Each of={store.chapters()} key={(ch) => ch.pos_id}>
              {(ch) => (
                <MenuItem
                  checked={store.activeChapter() === ch().name}
                  onSelect={() => store.run(`chapter-select ${ch().name}`)}
                  class="rounded px-2 py-1 text-xs hover:bg-accent"
                >
                  <Text class="text-xs text-popover-foreground">{ch().name}</Text>
                </MenuItem>
              )}
            </Each>
          </Menu>
        </View>
      </If>
      <If when={store.hoistDepth() > 0 && store.activeChapter() === "main"}>
        <View class="h-7 flex-row items-center justify-between border-b border-border bg-accent/70 px-2.5">
          <Text style={{ numberOfLines: 1 }} class="flex-1 text-xs font-medium text-accent-foreground">
            {`Hoisted: ${store.hoistLabel() ?? ""}`}
          </Text>
          <Button
            testID="btn-exit-hoist"
            onPress={() => store.run("dehoist")}
            class="h-5 rounded border border-border bg-background px-1.5 text-xs text-foreground hover:bg-accent"
          >
            Exit Hoist
          </Button>
        </View>
      </If>
      <Tree
        ref={tree}
        testID="outline-tree"
        items={store.items()}
        expanded={store.expanded()}
        selected={store.selectedId()}
        onExpandedChange={({ expanded: next }) => store.setExpanded(next)}
        onSelectedChange={({ selected }) => pick(selected)}
        onAction={({ id }) => store.startRename(id)}
        onContextMenu={async ({ pagePosition }) => {
          const id = await rowAt(pagePosition);
          if (id === null) showOutlineMenu(pagePosition);
          else {
            pick(id);
            showNodeMenu(id, pagePosition);
          }
        }}
        accessibilityLabel="Outline"
        class="flex-1"
        listClass="p-1"
        itemClass="group rounded-md hover:bg-accent selected:bg-primary/10 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring"
        itemStyle={{ height: settings.num("outline_row_height") }}
        renderItem={(entry) => <OutlineRow entry={entry} />}
      />
    </View>
  );
}
