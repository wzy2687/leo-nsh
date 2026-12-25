import { cleanup, effect, type InputRef, keymap, signal, Text, untracked, View } from "nsh";
import {
  Button,
  Editor,
  type EditorCommand,
  type EditorRef,
  type EditorSearchResult,
  type EditorSelection,
  Input,
  DockArea,
  Tooltip,
} from "nsh/base";
import { Menu, type MenuItem, Window } from "nsh/desktop";
import chevronDown from "../../assets/icons/chevron-down.svg";
import chevronUp from "../../assets/icons/chevron-up.svg";
import close from "../../assets/icons/close.svg";
import search from "../../assets/icons/search.svg";
import { wordWrapMenuItem } from "../appMenu";
import { editorFontFamily, settings } from "../settings";
import { bindShortcut, shortcutKeys, shortcutLabel } from "../shortcuts";
import type { BodySession, BodyTab } from "../bodyTabs";
import { store } from "../store";
import { BodyDockTab, BodyDockToolbar } from "./BodyTabBar";
import { Icon } from "../ui/Icon";

interface Shown {
  session: BodySession;
  text: string;
  language: string | null;
  /** The settings the editor was built with that it does not follow by itself (see `editorLook`). */
  look: string;
  selections?: EditorSelection[];
  focus?: boolean;
}

const editors = new Map<string, EditorRef>();
const activeEditor = () => editors.get(store.bodyTabs.active());

const findOpen = signal(false);
const findQuery = signal("");
const findReplacement = signal("");
const findCase = signal(false);
const findWord = signal(false);
const findRegex = signal(false);
const findResult = signal<EditorSearchResult>({ count: 0 });
const findNote = signal("");
let findInput: InputRef | undefined;

async function openFind() {
  const editor = activeEditor();
  if (!editor) return;
  const selected = await editor.selectedText();
  if (editor !== activeEditor()) return;
  if (selected && !selected.includes("\n")) findQuery.set(selected);
  findNote.set("");
  findOpen.set(true);
  requestAnimationFrame(() => findInput?.focus());
}

function closeFind() {
  findOpen.set(false);
  activeEditor()?.focus();
}

function findStep(direction: "findNext" | "findPrevious") {
  if (!findOpen()) void openFind();
  else activeEditor()?.run(direction);
}

async function replaceOne() {
  const editor = activeEditor();
  if (!editor) return;
  if (findResult().current == null) {
    editor.run("findNext");
    await editor.selections();
  }
  if (editor === activeEditor()) editor.replace(findReplacement());
}

async function replaceAll() {
  const editor = activeEditor();
  if (!editor) return;
  const { count } = await editor.replaceAll(findReplacement());
  findNote.set(count === 1 ? "Replaced 1" : `Replaced ${count}`);
}

function FindButton(props: { label: string; text?: string; icon?: typeof search; on?: boolean; disabled?: boolean; onPress: () => void }) {
  return (
    <Button
      onPress={props.onPress}
      disabled={props.disabled}
      accessibilityLabel={props.label}
      class="h-6 min-w-6 items-center justify-center rounded px-1.5 transition-colors hover:bg-accent active:bg-accent/60 disabled:opacity-35 focus-visible:outline-2 focus-visible:outline-ring"
      classList={{ "bg-accent": props.on === true }}
      tooltip={
        <Tooltip placement="bottom" class="rounded-md border border-border bg-popover px-2 py-1 shadow-md">
          <Text class="text-xs text-popover-foreground">{props.label}</Text>
        </Tooltip>
      }
    >
      {props.icon ? (
        <Icon src={props.icon} size={13} tone="muted" />
      ) : (
        <Text class="font-mono text-xs" classList={{ "text-foreground": props.on === true, "text-muted-foreground": props.on !== true }}>
          {props.text}
        </Text>
      )}
    </Button>
  );
}

function FindBar() {
  keymap.bind("escape", closeFind, { when: "always" });
  const none = () => findQuery() === "" || findResult().count === 0;
  const statusText = () => {
    if (findQuery() === "") return "";
    const { count, current, error } = findResult();
    if (error) return error;
    if (findNote()) return findNote();
    if (count === 0) return "No matches";
    return current == null ? `${count} found` : `${current + 1} of ${count}`;
  };
  const fieldClass = "h-6 flex-1 rounded border border-border bg-background px-2 text-xs text-foreground focus:border-ring";
  return (
    <View accessibilityLabel="Find and replace" class="gap-1 border-b border-border bg-muted/40 px-2 py-1">
      <View class="flex-row items-center gap-1">
        <Icon src={search} size={13} tone="muted" />
        <Input
          ref={findInput}
          value={findQuery()}
          onChange={({ value }) => {
            findQuery.set(value);
            findNote.set("");
          }}
          onSubmit={() => activeEditor()?.run("findNext")}
          selectTextOnFocus
          accessibilityLabel="Find in body"
          placeholder="Find"
          class={fieldClass}
        />
        <Text style={{ numberOfLines: 1 }} class="w-24 text-right text-xs text-muted-foreground" classList={{ "text-destructive": !!findResult().error && findQuery() !== "" }}>
          {statusText()}
        </Text>
        <FindButton label="Match case" text="Aa" on={findCase()} onPress={() => findCase.set(!findCase())} />
        <FindButton label="Whole word" text="ab" on={findWord()} onPress={() => findWord.set(!findWord())} />
        <FindButton label="Regular expression" text=".*" on={findRegex()} onPress={() => findRegex.set(!findRegex())} />
        <FindButton label={`Previous match (${shortcutLabel("findPrevious")})`} icon={chevronUp} disabled={none()} onPress={() => activeEditor()?.run("findPrevious")} />
        <FindButton label={`Next match (${shortcutLabel("findNext")})`} icon={chevronDown} disabled={none()} onPress={() => activeEditor()?.run("findNext")} />
        <FindButton label="Close find" icon={close} onPress={closeFind} />
      </View>
      <View class="flex-row items-center gap-1 pl-[17px]">
        <Input
          value={findReplacement()}
          onChange={({ value }) => findReplacement.set(value)}
          onSubmit={() => void replaceOne()}
          accessibilityLabel="Replace with"
          placeholder="Replace"
          class={fieldClass}
        />
        <FindButton label="Replace" text="Replace" disabled={none()} onPress={() => void replaceOne()} />
        <FindButton label="Replace all" text="All" disabled={none()} onPress={() => void replaceAll()} />
      </View>
    </View>
  );
}

function showBodyMenu(at: { x: number; y: number }) {
  const editor = activeEditor();
  if (!editor) return;
  const item = (label: string, command: EditorCommand, shortcut?: string): MenuItem => ({
    label,
    shortcut,
    onSelect: () => {
      editor.focus();
      editor.run(command);
    },
  });
  Menu.popup(
    [
      item("Cut", "cut", "mod+x"),
      item("Copy", "copy", "mod+c"),
      item("Paste", "paste", "mod+v"),
      item("Select All", "selectAll", "mod+a"),
      { type: "separator" },
      item("Undo Typing", "undo", "mod+z"),
      item("Redo Typing", "redo", "mod+shift+z"),
      { type: "separator" },
      { label: "Find and Replace…", shortcut: shortcutKeys("findInBody"), onSelect: () => void openFind() },
      item("Select Next Occurrence", "selectNextOccurrence", "mod+d"),
      item("Select All Occurrences", "selectAllOccurrences", "mod+shift+l"),
      { type: "separator" },
      wordWrapMenuItem(),
      item("Toggle Comment", "toggleComment", "mod+/"),
      item("Indent", "indent", "mod+]"),
      item("Outdent", "outdent", "mod+["),
      {
        label: "Lines",
        submenu: [
          item("Move Up", "moveLinesUp", "alt+up"),
          item("Move Down", "moveLinesDown", "alt+down"),
          item("Duplicate", "duplicateLinesDown", "alt+shift+down"),
          item("Delete", "deleteLine", "mod+shift+k"),
          item("Join", "joinLines", "ctrl+j"),
          { type: "separator" },
          item("Sort Ascending", "sortLinesAscending"),
          item("Sort Descending", "sortLinesDescending"),
          item("Trim Trailing Whitespace", "trimTrailingWhitespace"),
        ],
      },
      {
        label: "Case",
        submenu: [
          item("UPPER CASE", "transformToUppercase"),
          item("lower case", "transformToLowercase"),
          item("Title Case", "transformToTitleCase"),
        ],
      },
      {
        label: "Folding",
        submenu: [
          item("Fold", "fold"),
          item("Unfold", "unfold"),
          item("Fold All", "foldAll"),
          item("Unfold All", "unfoldAll"),
        ],
      },
    ],
    at,
  );
}

/** The `editor_rulers` setting as columns: "80, 120" gives [80, 120]. */
function rulers(): number[] {
  return settings
    .str("editor_rulers")
    .split(/[\s,;]+/)
    .map((part) => Number.parseInt(part, 10))
    .filter((n) => Number.isFinite(n) && n > 0 && n <= 400);
}

function BodyEditor(props: { shown: Shown; floating?: boolean }) {
  const { session, text, language, selections, focus } = props.shown;
  const pane = session.tab;
  const tabs = store.bodyTabs;
  const key = pane.key;
  const current = () => pane.session() === session;
  const active = () => current() && tabs.active() === key;
  let editor: EditorRef | undefined;
  function activate() {
    if (!current()) return;
    if (!active()) tabs.activate(key, false);
    store.activePane.set("body");
  }
  function caret(sels?: EditorSelection[]) {
    const head = sels?.[sels.length - 1]?.head;
    store.bodyCaret.set({ line: (head?.line ?? 0) + 1, column: (head?.column ?? 0) + 1, carets: sels?.length || 1 });
  }
  effect(() => {
    if (active()) caret(session.tab.selections);
  });
  let disposed = false;
  // Restore the caret after refs attach, before the next input event.
  void Promise.resolve().then(() => {
    if (disposed || !current()) return;
    if (selections?.length) editor?.setSelections(selections);
    if (focus && active()) editor?.focus();
  });
  cleanup(() => {
    disposed = true;
    if (editors.get(key) === editor) editors.delete(key);
  });

  effect(() => {
    const match = store.reveal();
    if (!active() || !match || match.gnx !== session.tab.gnx) return;
    requestAnimationFrame(() => {
      if (!active() || store.reveal() !== match) return;
      store.reveal.set(null);
      editor?.setSelections([{ anchor: match.anchor, head: match.head }]);
      editor?.scrollToLine(match.anchor.line);
    });
  });

  return (
    <Editor
      ref={(ref: EditorRef) => { editor = ref; editors.set(key, ref); }}
      testID={props.floating ? "floating-body" : pane.index() === 0 ? "body-editor" : pane.index() === 1 ? "body-editor-right" : `body-editor-${pane.index()}`}
      defaultValue={text}
      language={language}
      softWrap={pane.wrap()}
      tabSize={Math.abs(pane.tabWidth())}
      hardTabs={pane.tabWidth() > 0}
      fontFamily={editorFontFamily()}
      fontSize={settings.num("editor_font_size")}
      lineHeight={Math.round(settings.num("editor_font_size") * settings.num("editor_line_height"))}
      lineNumbers={settings.bool("editor_line_numbers")}
      highlighting={settings.bool("editor_syntax_highlighting")}
      activeLine={settings.bool("editor_active_line")}
      indentGuides={settings.bool("editor_indent_guides")}
      folding={settings.bool("editor_folding")}
      showWhitespaces={settings.bool("editor_show_whitespace")}
      rulers={rulers()}
      autoClose={settings.bool("editor_auto_close")}
      autoIndent={settings.bool("editor_auto_indent")}
      scrollBeyondLastLine={settings.bool("editor_scroll_beyond_last_line")}
      search={
        active() && findOpen() && findQuery() !== ""
          ? { query: findQuery(), caseSensitive: findCase(), wholeWord: findWord(), regex: findRegex() }
          : undefined
      }
      onSearchChange={({ result }) => { if (active()) findResult.set(result); }}
      onFindWithSelection={({ query }) => {
        findQuery.set(query);
        findNote.set("");
        findOpen.set(true);
      }}
      onSelectionChange={({ selections: sels }) => {
        if (!current() || disposed) return;
        session.tab.selections = sels;
        if (active()) caret(sels);
      }}
      onFocus={activate}
      onContextMenu={({ x, y }) => {
        activate();
        if (active()) showBodyMenu({ x, y });
      }}
      onChange={({ value }) => { if (!disposed) store.editBody(session, value); }}
      accessibilityLabel={props.floating ? "Floating body" : pane.index() === 0 ? "Body" : `Body ${pane.index() + 1}`}
      class="flex-1"
      classes={{ gutter: "border-r border-border bg-muted pl-2 pr-2", content: "pl-3" }}
    />
  );
}

/**
 * The settings an editor has to be built again for: after its font or the theme changes, an editor
 * that is already there keeps its text but loses the colors of its syntax highlighting.
 */
function editorLook(): string {
  return [
    settings.str("editor_font_family"),
    settings.num("editor_font_size"),
    settings.num("editor_line_height"),
    settings.bool("editor_syntax_highlighting"),
    settings.lookKey(),
  ].join("|");
}

const LANGUAGE_PAUSE_MS = 400;
const TYPING_MS = 3000;

function EditorGroup(props: { pane: BodyTab; floating?: boolean }) {
  const pane = props.pane;
  const shown = signal<Shown | null>(null);
  let pending: ReturnType<typeof setTimeout> | null = null;
  const rest = () => {
    if (pending) clearTimeout(pending);
    pending = null;
  };
  cleanup(rest);
  effect(() => {
    const current = pane.session();
    const language = pane.language();
    const look = editorLook();
    const now = untracked(shown);
    rest();
    if (!current) {
      shown.set(null);
    } else if (!now || now.session !== current) {
      shown.set({ session: current, text: current.text, language, look, selections: current.tab.selections });
    } else if (now.language !== language || now.look !== look) {
      // Rebuilding while typing can discard changes still in flight from the native editor.
      // Track edits only while a rebuild is pending and wait for a pause in this tab.
      const lastEdit = pane.lastEdit();
      pending = setTimeout(async () => {
        const selections = await editors.get(pane.key)?.selections();
        if (pane.lastEdit() !== lastEdit || pane.session() !== current || pane.language() !== language || editorLook() !== look) return;
        shown.set({
          session: current,
          text: current.text,
          language,
          look,
          selections,
          focus: store.bodyTabs.active() === pane.key && Date.now() - lastEdit < TYPING_MS,
        });
      }, LANGUAGE_PAUSE_MS);
    }
  });

  return (
    <View class="flex-1 bg-background">
      {shown() ? <BodyEditor shown={shown()!} floating={props.floating} /> : null}
    </View>
  );
}

function FloatingEditor(props: { pane: BodyTab }) {
  bindShortcut("save", () => void store.saveActive());
  return (
    <View class="flex-1 bg-background">
      <View class="h-8 flex-row items-center gap-2 border-b border-border bg-muted/40 px-2">
        <Text class="flex-1 text-xs text-foreground" style={{ numberOfLines: 1 }}>{props.pane.label()}</Text>
        <Button testID="dock-editor" accessibilityLabel="Return to Main Window" class="rounded px-2 py-1 hover:bg-accent"
          onPress={() => store.bodyTabs.restore(props.pane.key)}>
          <Text class="text-xs text-foreground">Return to Main Window</Text>
        </Button>
      </View>
      <EditorGroup pane={props.pane} floating />
    </View>
  );
}

export function BodyPane() {
  bindShortcut("toggleWordWrap", () => store.toggleWordWrap());
  bindShortcut("findInBody", () => void openFind());
  bindShortcut("findNext", () => findStep("findNext"));
  bindShortcut("findPrevious", () => findStep("findPrevious"));
  bindShortcut("focusBody", () => activeEditor()?.focus());
  let handled = store.bodyFocusRequests();
  effect(() => {
    const req = store.bodyFocusRequests();
    if (req === handled) return;
    handled = req;
    const key = untracked(store.bodyTabs.active);
    void Promise.resolve().then(() => {
      if (store.bodyFocusRequests() === req && store.bodyTabs.active() === key && store.editingId() === null) {
        activeEditor()?.focus();
      }
    });
  });

  return (
    <View class="flex-1 bg-background">
      <If when={findOpen() && store.selectedId() !== null}>
        <FindBar />
      </If>
      <If when={store.selectedId() !== null}>
        <DockArea
          class="flex-1 bg-background"
          compact={false}
          layout={store.bodyTabs.dock()}
          onLayoutChange={({ layout }) => store.bodyTabs.rearrange(layout)}
          onPanelDropOutside={({ panel, screenPoint }) => store.bodyTabs.detach(panel, screenPoint ?? undefined)}
          tabBarClass="h-8 flex-row items-center border-b border-border bg-muted/40 px-1"
          tabClass="justify-center px-0.5"
          handleClass="bg-border group-hover:bg-primary group-active:bg-primary"
          dropIndicatorClass="border border-primary bg-primary/15"
          renderTab={(tab) => <BodyDockTab tab={tab} />}
          renderToolbar={(tab) => <BodyDockToolbar tab={tab} />}
          renderDragPreview={(tab) => (
            <View class="rounded-md border border-primary bg-background px-3 py-1">
              <Text class="text-xs text-foreground">{store.bodyTabs.panel(tab.panel)?.label()}</Text>
            </View>
          )}
          renderPanel={(panel) => <EditorGroup pane={store.bodyTabs.panel(panel.id)!} />}
        />
      </If>
      <If when={store.selectedId() === null}>
        <View class="flex-1 items-center justify-center">
          <Text class="text-sm text-muted-foreground">{store.files().length === 0 ? "No outline open" : "No node selected"}</Text>
        </View>
      </If>
      <Each of={store.bodyTabs.floating()} key={(item) => item.key}>
        {(item) => (
          <Window id={item().key} parent="main" title={store.bodyTabs.panel(item().key)?.label() ?? "LeoNSH"}
            defaultSize={item().size ?? { width: 640, height: 480 }} defaultPosition={item().position}
            onBoundsChange={({ bounds }) => {
              const state = Window.get(item().key)?.state();
              if (state && !state.minimized && state.mode === "normal") {
                store.bodyTabs.windowBounds(item().key, bounds.origin, state.contentBounds.size);
              }
            }}
            minSize={{ width: 320, height: 200 }} open
            onOpenChange={({ open }) => {
              if (!open) store.bodyTabs.restore(item().key);
            }}
            onFocusChange={({ focused }) => {
              if (focused && store.bodyTabs.active() !== item().key) store.bodyTabs.activate(item().key);
            }}>
            <FloatingEditor pane={store.bodyTabs.panel(item().key)!} />
          </Window>
        )}
      </Each>
    </View>
  );
}
