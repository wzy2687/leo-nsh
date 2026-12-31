import { cleanup, Clipboard, type JSX, type KeyEvent, Scroll, signal, Text, token, type Tokens, View, type ViewRef } from "nsh";
import { Button, Editor, Input, Menu, MenuItem, NumberInput, Switch, Tooltip } from "nsh/base";
import { Window } from "nsh/desktop";
import check from "../../assets/icons/check.svg";
import chevron from "../../assets/icons/chevron-right.svg";
import close from "../../assets/icons/close.svg";
import plus from "../../assets/icons/plus.svg";
import reset from "../../assets/icons/reset.svg";
import {
  editorFontFamily,
  SETTING_GROUPS,
  SETTINGS,
  type SettingDef,
  type SettingGroup,
  settings,
  shownScheme,
} from "../settings";
import {
  commandsOn,
  defaultShortcuts,
  isCustomShortcut,
  keysOf,
  keystrokeLabel,
  keystrokeProblem,
  keystrokeOf,
  setShortcutRecorder,
  shortcutGroups,
  type ShortcutName,
} from "../shortcuts";
import { displayName, store } from "../store";
import { ACCENT_PRESETS, EDITABLE_TOKENS, isHexColor, type ThemeDef } from "../themes";
import { Icon } from "../ui/Icon";
import { SyncSettings } from "./SyncSettings";

type Page = SettingGroup | "shortcuts" | "json" | "sync";

const PAGES: { id: Page; title: string }[] = [
  ...SETTING_GROUPS.map((g) => ({ id: g.id as Page, title: g.title })),
  { id: "sync", title: "Sync" },
  { id: "shortcuts", title: "Shortcuts" },
  { id: "json", title: "As JSON" },
];

const page = signal<Page>("appearance");
const query = signal("");

/** Opens the settings window, on `at` when given. */
export function showSettings(at?: Page) {
  if (at) page.set(at);
  query.set("");
  store.settingsOpen.set(true);
}

/**
 * Text fields take what was typed when they are left or Return is pressed. Closing the window
 * does neither, so the fields that hold something not yet taken are asked for it then.
 */
const untaken = new Set<() => void>();
function takeUntaken() {
  for (const take of [...untaken]) take();
}
/** For a field's component: `commit` runs when the window closes and when the field goes away. */
function commitOnLeave(commit: () => void) {
  untaken.add(commit);
  cleanup(() => {
    commit();
    untaken.delete(commit);
  });
}

const fieldClass = "h-7 rounded-md border border-input bg-background px-2 text-xs text-foreground focus-visible:border-ring";
const buttonClass =
  "h-7 flex-row items-center justify-center gap-1.5 rounded-md border border-border bg-background px-2.5 transition-colors hover:bg-accent active:bg-accent/60 disabled:opacity-35 focus-visible:outline-2 focus-visible:outline-ring";

function TextButton(props: { testID?: string; label: string; hint?: string; disabled?: boolean; onPress: () => void }) {
  return (
    <Button testID={props.testID} onPress={props.onPress} disabled={props.disabled} accessibilityLabel={props.hint ?? props.label} class={buttonClass}>
      <Text class="text-xs text-foreground">{props.label}</Text>
    </Button>
  );
}

function Hint(props: { text: string }) {
  return (
    <Tooltip placement="bottom" class="rounded-md border border-border bg-popover px-2 py-1 shadow-md">
      <Text class="text-xs text-popover-foreground">{props.text}</Text>
    </Tooltip>
  );
}

function Section(props: { title: string; note?: string; children?: JSX.Element; action?: JSX.Element }) {
  return (
    <View class="gap-1.5">
      <View class="flex-row items-end gap-2 px-1">
        <View class="flex-1 gap-0.5">
          <Text role="header" class="text-xs font-medium text-muted-foreground">
            {props.title}
          </Text>
          <If when={!!props.note}>
            <Text class="text-xs text-muted-foreground">{props.note}</Text>
          </If>
        </View>
        {props.action}
      </View>
      <View class="rounded-md border border-border bg-card">{props.children}</View>
    </View>
  );
}

// ---- One setting ----

function BoolControl(props: { def: SettingDef }) {
  const key = props.def.key;
  return (
    <Switch
      testID={`set-${key}`}
      checked={settings.userValue(key) === true}
      onChange={({ checked }) => settings.set(key, checked)}
      accessibilityLabel={props.def.label}
      class="h-6 justify-center"
      trackClass="h-5 w-9 justify-center rounded-full bg-input px-0.5 transition-colors checked:bg-primary"
      thumbClass="size-4 rounded-full bg-background shadow-sm transition-transform checked:translate-x-4"
    />
  );
}

function NumberControl(props: { def: SettingDef }) {
  const def = props.def;
  const stepClass = "h-7 w-6 items-center justify-center hover:bg-accent active:bg-accent/60 disabled:opacity-35";
  return (
    <NumberInput
      testID={`set-${def.key}`}
      value={Number(settings.userValue(def.key))}
      min={def.min}
      max={def.max}
      step={def.step ?? 1}
      onChange={({ value }) => {
        // A number still being typed ("1" on the way to "16") is not taken until it is one the
        // setting allows; the field holds it to the limits itself when it is left.
        if (value === null) return;
        if (def.min !== undefined && value < def.min) return;
        if (def.max !== undefined && value > def.max) return;
        // Leo has no tab width of 0: a step over it goes on to the other side.
        const now = Number(settings.userValue(def.key));
        if (def.key === "tab_width" && value === 0) {
          if (Math.abs(now) === 1) settings.set(def.key, -now);
        } else settings.set(def.key, value);
      }}
      accessibilityLabel={def.label}
      class="h-7 w-28 flex-row items-center overflow-hidden rounded-md border border-input bg-background"
      inputClass="h-7 flex-1 text-center text-xs text-foreground"
      decrementButtonClass={stepClass}
      incrementButtonClass={stepClass}
      decrementButton={<Text class="text-sm text-muted-foreground">−</Text>}
      incrementButton={<Text class="text-sm text-muted-foreground">+</Text>}
    />
  );
}

function TextControl(props: { def: SettingDef }) {
  const def = props.def;
  // Taken when the field is left or Return is pressed: half a font name is no font.
  const draft = signal<string | null>(null);
  const commit = () => {
    const text = draft();
    if (text === null) return;
    draft.set(null);
    settings.set(def.key, text.trim());
  };
  commitOnLeave(commit);
  return (
    <Input
      testID={`set-${def.key}`}
      value={draft() ?? String(settings.userValue(def.key))}
      onChange={({ value }) => draft.set(value)}
      onSubmit={commit}
      onBlur={commit}
      accessibilityLabel={def.label}
      placeholder={def.placeholder ?? ""}
      class={`${fieldClass} w-52`}
    />
  );
}

function ChoiceControl(props: { def: SettingDef }) {
  const def = props.def;
  const title = () => def.choices?.find((c) => c.value === settings.userValue(def.key))?.title ?? String(settings.userValue(def.key));
  return (
    <Menu
      offset={4}
      align="end"
      popupClass="max-h-80 min-w-44 rounded-md border border-border bg-popover p-1 shadow-md"
      trigger={
        <Button testID={`set-${def.key}`} hasPopup accessibilityLabel={`${def.label}: ${title()}`} class={`${buttonClass} min-w-36 justify-between`}>
          <Text class="text-xs text-foreground">{title()}</Text>
          <View class="rotate-90">
            <Icon src={chevron} size={10} tone="muted" />
          </View>
        </Button>
      }
    >
      <Each of={def.choices ?? []}>
        {(choice) => (
          <MenuItem
            checked={settings.userValue(def.key) === choice().value}
            onSelect={() => settings.set(def.key, choice().value)}
            class="rounded px-2 py-1.5 hover:bg-accent focus:bg-accent checked:bg-accent/60"
          >
            <Text class="text-sm text-popover-foreground">{choice().title}</Text>
          </MenuItem>
        )}
      </Each>
    </Menu>
  );
}

function Control(props: { def: SettingDef }) {
  switch (props.def.kind) {
    case "bool":
      return <BoolControl def={props.def} />;
    case "int":
    case "float":
      return <NumberControl def={props.def} />;
    case "choice":
      return <ChoiceControl def={props.def} />;
    default:
      return <TextControl def={props.def} />;
  }
}

function ResetButton(props: { label: string; shown: boolean; onPress: () => void; testID?: string }) {
  return (
    <View class="w-6 items-center">
      <If when={props.shown}>
        <Button
          testID={props.testID}
          onPress={props.onPress}
          accessibilityLabel={props.label}
          tooltip={<Hint text={props.label} />}
          class="h-6 w-6 items-center justify-center rounded hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring"
        >
          <Icon src={reset} size={12} tone="muted" />
        </Button>
      </If>
    </View>
  );
}

function SettingRow(props: { def: SettingDef; first: boolean }) {
  const def = props.def;
  const fromOutline = () => settings.outlineValue(def.key);
  const directive = () => def.key === "body_pane_wraps" ? store.state().selectedWrapDirective : null;
  return (
    <View testID={`setting-${def.key}`} class="min-h-11 flex-row items-center gap-3 px-3 py-2" classList={{ "border-t border-border": !props.first }}>
      <View class="flex-1 gap-0.5">
        <Text class="text-sm text-foreground">{def.label}</Text>
        <If when={!!def.help}>
          <Text class="text-xs text-muted-foreground">{def.help}</Text>
        </If>
        <If when={!!directive()}>
          <Text testID="wrap-source" class="text-xs text-primary">
            {`The current node follows ${directive()}.`}
          </Text>
        </If>
        <If when={fromOutline() !== undefined && !directive()}>
          <Text testID={`outline-says-${def.key}`} class="text-xs text-primary">
            {`This outline's @settings set ${def.key} = ${String(fromOutline())}, which wins here.`}
          </Text>
        </If>
      </View>
      <Control def={def} />
      <ResetButton testID={`reset-${def.key}`} label="Back to the default" shown={!settings.isDefault(def.key)} onPress={() => settings.reset(def.key)} />
    </View>
  );
}

function SettingList(props: { defs: SettingDef[] }) {
  return <Each of={props.defs}>{(def, index) => <SettingRow def={def()} first={index() === 0} />}</Each>;
}

// ---- Appearance ----

function SchemeButton(props: { value: string; title: string }) {
  const on = () => settings.userValue("color_scheme") === props.value;
  return (
    <Button
      testID={`scheme-${props.value}`}
      onPress={() => {
        takeUntaken();
        settings.set("color_scheme", props.value);
      }}
      accessibilityLabel={`${props.title} appearance`}
      accessibilityDescription={on() ? "Chosen" : undefined}
      class="h-7 flex-1 items-center justify-center rounded transition-colors hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring"
      classList={{ "bg-primary hover:bg-primary": on() }}
    >
      <Text class="text-xs" classList={{ "text-primary-foreground font-medium": on(), "text-foreground": !on() }}>
        {props.title}
      </Text>
    </Button>
  );
}

function side(theme: ThemeDef, scheme: "light" | "dark", name: string, fallback: string): string {
  const v = theme[scheme][name] ?? theme.light[name];
  return typeof v === "string" ? v : fallback;
}

function ThemeSwatch(props: { theme: ThemeDef; scheme: "light" | "dark" }) {
  const neutral = props.scheme === "light" ? { bg: "#ffffff", fg: "#0a0a0a", muted: "#f5f5f5", primary: "#171717" } : { bg: "#0a0a0a", fg: "#fafafa", muted: "#262626", primary: "#e5e5e5" };
  const bg = side(props.theme, props.scheme, "background", neutral.bg);
  const fg = side(props.theme, props.scheme, "foreground", neutral.fg);
  const muted = side(props.theme, props.scheme, "muted", neutral.muted);
  const primary = side(props.theme, props.scheme, "primary", neutral.primary);
  return (
    <View class="h-12 flex-1 gap-1 p-1.5" style={{ backgroundColor: bg }}>
      <View class="h-1.5 w-8 rounded-full" style={{ backgroundColor: primary }} />
      <View class="h-1 w-10 rounded-full" style={{ backgroundColor: fg }} />
      <View class="h-1 w-6 rounded-full" style={{ backgroundColor: fg, opacity: 0.5 }} />
      <View class="h-1.5 w-full rounded-sm" style={{ backgroundColor: muted }} />
    </View>
  );
}

function ThemeCard(props: { theme: ThemeDef }) {
  const theme = props.theme;
  const on = () => settings.userValue("theme") === theme.id;
  return (
    <View class="w-[136px] gap-1">
      <Button
        testID={`theme-${theme.id}`}
        onPress={() => settings.set("theme", theme.id)}
        accessibilityLabel={`${theme.name} theme`}
        accessibilityDescription={on() ? "Chosen" : undefined}
        class="overflow-hidden rounded-md border-2 border-border transition-colors hover:border-ring focus-visible:outline-2 focus-visible:outline-ring"
        classList={{ "border-primary hover:border-primary": on() }}
      >
        <View class="flex-row">
          <ThemeSwatch theme={theme} scheme="light" />
          <ThemeSwatch theme={theme} scheme="dark" />
        </View>
      </Button>
      <View class="h-5 flex-row items-center gap-1 px-0.5">
        <If when={on()}>
          <Icon src={check} size={11} tone="primary" />
        </If>
        <Text style={{ numberOfLines: 1 }} class="flex-1 text-xs" classList={{ "text-foreground font-medium": on(), "text-muted-foreground": !on() }}>
          {theme.name}
        </Text>
        <If when={theme.custom === true}>
          <Button
            testID={`remove-theme-${theme.id}`}
            onPress={() => settings.removeTheme(theme.id)}
            accessibilityLabel={`Remove the ${theme.name} theme`}
            tooltip={<Hint text="Remove this theme" />}
            class="h-5 w-5 items-center justify-center rounded hover:bg-accent"
          >
            <Icon src={close} size={10} tone="muted" />
          </Button>
        </If>
      </View>
    </View>
  );
}

function AccentPicker() {
  // What is being typed; null while the field shows the setting. (An emptied field is "": it
  // stays empty, and leaving it so takes the accent away.)
  const draft = signal<string | null>(null);
  const current = () => String(settings.userValue("accent_color"));
  const take = (text: string) => {
    const t = text.trim();
    const hex = t === "" || t.startsWith("#") ? t : `#${t}`;
    if (hex === "" || isHexColor(hex)) {
      settings.set("accent_color", hex);
      draft.set(null);
    }
  };
  const choose = (color: string) => {
    draft.set(null);
    settings.set("accent_color", color);
  };
  commitOnLeave(() => {
    const text = draft();
    if (text !== null) take(text);
  });
  return (
    <View class="flex-row flex-wrap items-center gap-2 px-3 py-2.5">
      <Button
        testID="accent-none"
        onPress={() => choose("")}
        accessibilityLabel="The theme's own accent"
        class={buttonClass}
        classList={{ "border-primary": current() === "" }}
      >
        <Text class="text-xs text-foreground">Theme's own</Text>
      </Button>
      <Each of={ACCENT_PRESETS}>
        {(preset) => (
          <Button
            testID={`accent-${preset().name.toLowerCase()}`}
            onPress={() => choose(preset().color)}
            accessibilityLabel={`${preset().name} accent`}
            tooltip={<Hint text={preset().name} />}
            class="size-6 items-center justify-center rounded-full border-2 border-transparent focus-visible:outline-2 focus-visible:outline-ring"
            classList={{ "border-foreground": current() === preset().color }}
          >
            <View class="size-4 rounded-full" style={{ backgroundColor: preset().color }} />
          </Button>
        )}
      </Each>
      <Input
        testID="accent-hex"
        value={draft() ?? current()}
        onChange={({ value }) => draft.set(value)}
        onSubmit={() => take(draft() ?? current())}
        onBlur={() => {
          const text = draft();
          if (text !== null) take(text);
        }}
        accessibilityLabel="Accent color as hex"
        placeholder="#rrggbb"
        class={`${fieldClass} w-24 font-mono`}
      />
    </View>
  );
}

function ColorRow(props: { name: string; does: string; first: boolean }) {
  const draft = signal<string | null>(null);
  let draftScheme: "light" | "dark" = shownScheme();
  const problem = signal("");
  const mine = () => settings.themeOverrides()[shownScheme()][props.name];
  const shown = () => token(props.name as keyof Tokens) as string;
  const commit = () => {
    const text = draft();
    if (text === null) return;
    draft.set(null);
    const t = text.trim();
    const value = /^[0-9a-f]{3,8}$/i.test(t) ? `#${t}` : t;
    problem.set(settings.setThemeColor(draftScheme, props.name, value === "" ? null : value));
  };
  commitOnLeave(commit);
  return (
    <View class="min-h-10 flex-row items-center gap-3 px-3 py-1.5" classList={{ "border-t border-border": !props.first }}>
      <View testID={`swatch-${props.name}`} class="size-5 rounded border border-border" style={{ backgroundColor: shown() }} />
      <View class="flex-1 gap-0.5">
        <Text class="font-mono text-xs text-foreground">{props.name}</Text>
        <Text class="text-xs" classList={{ "text-destructive": problem() !== "", "text-muted-foreground": problem() === "" }}>
          {problem() !== "" ? problem() : props.does}
        </Text>
      </View>
      <Input
        testID={`color-${props.name}`}
        value={draft() ?? mine() ?? ""}
        onChange={({ value }) => {
          if (draft() === null) draftScheme = shownScheme();
          draft.set(value);
        }}
        onSubmit={commit}
        onBlur={commit}
        accessibilityLabel={`${props.name} color`}
        placeholder={shown()}
        class={`${fieldClass} w-32 font-mono`}
      />
      <ResetButton
        label="The theme's own color"
        shown={mine() !== undefined}
        onPress={() => {
          draft.set(null);
          problem.set(settings.setThemeColor(shownScheme(), props.name, null));
        }}
      />
    </View>
  );
}

function AddTheme() {
  const name = signal("");
  const text = signal("");
  const note = signal("");
  const add = () => {
    const problem = settings.addTheme(name(), text());
    note.set(problem);
    if (problem === "") {
      name.set("");
      text.set("");
      note.set("Added and chosen.");
    }
  };
  return (
    <View class="gap-2 px-3 py-2.5">
      <Text class="text-xs text-muted-foreground">
        Paste a theme from shadcn/ui or tweakcn: the cssVars JSON, or the CSS with its :root and .dark blocks. Colors may be written any way CSS writes them.
      </Text>
      <Input
        testID="theme-text"
        multiline
        autoCorrect={false}
        autoCapitalize="none"
        value={text()}
        onChange={({ value }) => text.set(value)}
        accessibilityLabel="Theme as JSON or CSS"
        placeholder={':root { --background: #fdf6e3; --foreground: #586e75; --primary: #268bd2; }\n.dark { --background: #002b36; --foreground: #93a1a1; }'}
        class="h-24 rounded-md border border-input bg-background px-2 py-1.5 font-mono text-xs text-foreground focus-visible:border-ring"
      />
      <View class="flex-row items-center gap-2">
        <Input testID="theme-name" value={name()} onChange={({ value }) => name.set(value)} onSubmit={add} accessibilityLabel="Name of the theme" placeholder="Name" class={`${fieldClass} w-44`} />
        <TextButton testID="theme-add" label="Add theme" disabled={name().trim() === "" || text().trim() === ""} onPress={add} />
        <Text testID="theme-note" style={{ numberOfLines: 2 }} class="flex-1 text-xs text-muted-foreground">
          {note()}
        </Text>
      </View>
    </View>
  );
}

function AppearancePage() {
  const outlineSays = () =>
    ["color_scheme", "theme", "accent_color"].filter((k) => settings.outlineValue(k) !== undefined).map((k) => `${k} = ${String(settings.outlineValue(k))}`);
  const anyColor = () => Object.keys(settings.themeOverrides().light).length + Object.keys(settings.themeOverrides().dark).length > 0;
  return (
    <View class="gap-5">
      <If when={outlineSays().length > 0}>
        <Text testID="outline-says-appearance" class="px-1 text-xs text-primary">
          {`This outline's @settings set ${outlineSays().join(", ")}, which wins while it is the open outline.`}
        </Text>
      </If>
      <If when={settings.themeProblem() !== ""}>
        <Text class="px-1 text-xs text-destructive">{`The theme could not be shown: ${settings.themeProblem()}`}</Text>
      </If>
      <Section title="Appearance">
        <View class="flex-row gap-1 p-1">
          <SchemeButton value="system" title="Follow the system" />
          <SchemeButton value="light" title="Light" />
          <SchemeButton value="dark" title="Dark" />
        </View>
      </Section>
      <Section title="Theme" note="Each theme has a light and a dark side.">
        <View class="flex-row flex-wrap gap-3 p-3">
          <Each of={settings.themes()} key={(t) => t.id}>
            {(theme) => <ThemeCard theme={theme()} />}
          </Each>
        </View>
      </Section>
      <Section title="Accent color" note="Selection, switches and indicators. A hex color of your own works too.">
        <AccentPicker />
      </Section>
      <Section
        title={`Colors of the ${shownScheme()} appearance`}
        note="Over the theme. A color as hex (#1d4ed8) or as CSS writes it. Switch the appearance to change the other side."
        action={<TextButton testID="reset-colors" label="Reset colors" disabled={!anyColor()} onPress={() => settings.resetThemeColors()} />}
      >
        <Each of={EDITABLE_TOKENS}>{(t, index) => <ColorRow name={t().name} does={t().does} first={index() === 0} />}</Each>
      </Section>
      <Section title="Add a theme">
        <AddTheme />
      </Section>
    </View>
  );
}

// ---- Shortcuts ----

const recording = signal<ShortcutName | null>(null);
const recordNote = signal<{ name: ShortcutName; text: string } | null>(null);

function commandTitle(name: ShortcutName): string {
  for (const group of shortcutGroups) {
    const item = group.items.find((i) => i.name === name);
    if (item) return item.does;
  }
  return name;
}

function takeKeystroke(name: ShortcutName, keystroke: string | null) {
  recording.set(null);
  if (keystroke === null) return;
  const parts = keystroke.split("+");
  const key = parts[parts.length - 1];
  const bare = parts.length === 1 || (parts.length === 2 && parts[0] === "shift");
  if (bare && !/^f\d{1,2}$/.test(key)) {
    recordNote.set({ name, text: `${keystrokeLabel(keystroke)} types text: use it with ⌘, ⌃ or ⌥, or use a function key.` });
    return;
  }
  const problem = keystrokeProblem(keystroke);
  if (problem) {
    recordNote.set({ name, text: problem });
    return;
  }
  const others = commandsOn(keystroke, name);
  const keys = keysOf(name);
  if (!commandsOn(keystroke).includes(name)) settings.setShortcut(name, [...keys, keystroke]);
  recordNote.set(
    others.length > 0
      ? { name, text: `${keystrokeLabel(keystroke)} also runs: ${others.map(commandTitle).join(", ")}. The command bound last takes it.` }
      : null,
  );
}

function Recorder(props: { name: ShortcutName }) {
  let view: ViewRef | undefined;
  const take = (keystroke: string | null) => takeKeystroke(props.name, keystroke);
  // Shortcuts of the menu bar come here while this waits, instead of running their commands.
  // Only this recorder's own claim ends with it: another one may have taken over by then.
  cleanup(setShortcutRecorder((keystroke) => take(keystroke)));
  requestAnimationFrame(() => view?.focus());
  return (
    <View
      ref={view}
      testID="shortcut-recorder"
      focusable
      captureKeys="all"
      onKeyDown={(e: KeyEvent) => {
        const keystroke = keystrokeOf(e);
        if (keystroke === null) return;
        take(keystroke === "escape" ? null : keystroke);
      }}
      onBlur={() => take(null)}
      accessibilityLabel="Press the keys of the shortcut. Escape cancels."
      class="h-6 items-center justify-center rounded border border-ring bg-background px-2"
    >
      <Text class="text-xs text-foreground">Press the keys… Esc cancels</Text>
    </View>
  );
}

function ShortcutRow(props: { name: ShortcutName; does: string; first: boolean }) {
  const name = props.name;
  const remove = (keystroke: string) => {
    settings.setShortcut(name, keysOf(name).filter((k) => k !== keystroke));
    recordNote.set(null);
  };
  return (
    <View testID={`shortcut-${name}`} class="min-h-9 flex-row items-center gap-2 px-3 py-1" classList={{ "border-t border-border": !props.first }}>
      <View class="flex-1 gap-0.5">
        <Text class="text-sm text-foreground">{props.does}</Text>
        <If when={recordNote()?.name === name}>
          <Text testID="shortcut-note" class="text-xs text-primary">
            {recordNote()?.text ?? ""}
          </Text>
        </If>
      </View>
      <View class="flex-row flex-wrap items-center justify-end gap-1.5">
        <Each of={keysOf(name)}>
          {(keystroke) => (
            <View class="h-6 flex-row items-center gap-1 rounded border border-border bg-muted pl-1.5 pr-0.5">
              <Text class="font-mono text-xs text-foreground">{keystrokeLabel(keystroke())}</Text>
              <Button
                onPress={() => remove(keystroke())}
                accessibilityLabel={`Remove ${keystrokeLabel(keystroke())}`}
                class="h-4 w-4 items-center justify-center rounded hover:bg-accent"
              >
                <Icon src={close} size={8} tone="muted" />
              </Button>
            </View>
          )}
        </Each>
        {recording() === name ? (
          <Recorder name={name} />
        ) : (
          <Button
            testID={`record-${name}`}
            onPress={() => {
              recordNote.set(null);
              recording.set(name);
            }}
            accessibilityLabel={`Add a shortcut for: ${props.does}`}
            tooltip={<Hint text="Add a shortcut" />}
            class="h-6 w-6 items-center justify-center rounded border border-border bg-background hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring"
          >
            <Icon src={plus} size={11} tone="muted" />
          </Button>
        )}
      </View>
      <ResetButton
        testID={`reset-shortcut-${name}`}
        label={`Back to ${defaultShortcuts[name].map(keystrokeLabel).join(", ") || "none"}`}
        shown={isCustomShortcut(name)}
        onPress={() => {
          settings.setShortcut(name, null);
          recordNote.set(null);
        }}
      />
    </View>
  );
}

function ShortcutsPage() {
  const anyCustom = () => Object.keys(settings.shortcutOverrides()).length > 0;
  return (
    <View class="gap-5">
      <View class="flex-row items-center gap-2 px-1">
        <Text class="flex-1 text-xs text-muted-foreground">
          Press + and then the keys. With the caret in the body, the editor's own keys (⌥ with arrows, ⌃D) stay the editor's.
        </Text>
        <TextButton testID="reset-shortcuts" label="Reset all" disabled={!anyCustom()} onPress={() => settings.resetShortcuts()} />
      </View>
      <Each of={shortcutGroups}>
        {(group) => (
          <Section title={group().title} note={group().note}>
            <Each of={group().items}>{(item, index) => <ShortcutRow name={item().name} does={item().does} first={index() === 0} />}</Each>
          </Section>
        )}
      </Each>
    </View>
  );
}

// ---- As JSON ----

function JsonPage() {
  const doc = signal({ text: settings.exportJson() });
  const note = signal("");
  let draft = doc().text;
  const reload = (message: string) => {
    draft = settings.exportJson();
    doc.set({ text: draft });
    note.set(message);
  };
  return (
    <View class="flex-1 gap-2">
      <Text class="px-1 text-xs text-muted-foreground">
        Everything you changed, as JSON: only what differs from the defaults is here. Edit it and press Apply, or copy it to another machine.
      </Text>
      <View class="flex-row items-center gap-2 px-1">
        <TextButton
          testID="json-apply"
          label="Apply"
          onPress={() => {
            const done = settings.importJson(draft);
            if (!done.taken) {
              note.set(done.note);
              return;
            }
            // Shortcuts written by hand may name keys that cannot be bound: say which.
            const unbound: string[] = [];
            for (const [name, keys] of Object.entries(settings.shortcutOverrides())) {
              for (const key of keys ?? []) if (keystrokeProblem(key)) unbound.push(`${key} (${name})`);
            }
            const said = [done.note || "Applied.", unbound.length > 0 ? `Cannot be shortcuts, not bound: ${unbound.join(", ")}` : ""];
            reload(said.filter(Boolean).join(" "));
          }}
        />
        <TextButton
          testID="json-copy"
          label="Copy"
          onPress={() => void Clipboard.writeText(draft).then((r) => note.set(r === "written" ? "Copied." : "Could not copy."))}
        />
        <TextButton testID="json-reload" label="Discard edits" onPress={() => reload("")} />
        <View class="flex-1" />
        <TextButton
          testID="reset-everything"
          label="Reset everything"
          hint="Back to the defaults: settings, shortcuts and colors"
          onPress={() => {
            settings.resetAll();
            reload("Everything is back to the defaults.");
          }}
        />
      </View>
      <Text testID="json-note" class="h-4 px-1 text-xs text-primary">
        {note()}
      </Text>
      <View class="h-[440px] overflow-hidden rounded-md border border-border">
        {doc() ? <JsonEditor text={doc().text} onChange={(value) => (draft = value)} /> : null}
      </View>
    </View>
  );
}

function JsonEditor(props: { text: string; onChange: (value: string) => void }) {
  return (
    <Editor
      testID="settings-json"
      defaultValue={props.text}
      language="json"
      fontFamily={editorFontFamily()}
      tabSize={2}
      onChange={({ value }) => props.onChange(value)}
      accessibilityLabel="Settings as JSON"
      class="flex-1"
      classes={{ gutter: "border-r border-border bg-muted pl-2 pr-2", content: "pl-3" }}
    />
  );
}

// ---- The window ----

function GroupPage(props: { group: SettingGroup }) {
  const group = () => SETTING_GROUPS.find((g) => g.id === props.group) ?? SETTING_GROUPS[0];
  const defs = () => SETTINGS.filter((d) => d.group === props.group && !d.hidden);
  return (
    <Section title={group().title} note={group().note}>
      <SettingList defs={defs()} />
    </Section>
  );
}

function matches(def: SettingDef, q: string): boolean {
  const text = `${def.label} ${def.key} ${def.key.replace(/_/g, " ")} ${def.help ?? ""}`.toLowerCase();
  const aliases = def.key === "body_pane_wraps" ? " soft wrap body-pane-wraps 自动换行 自动折行" : "";
  return q.split(/\s+/).every((word) => (text + aliases).includes(word));
}

function SearchResults() {
  const found = () => SETTINGS.filter((d) => !d.hidden && matches(d, query().trim().toLowerCase()));
  return (
    <If
      when={found().length > 0}
      else={
        <Text testID="settings-none" class="px-1 text-sm text-muted-foreground">
          No setting matches. Themes and colors are under Appearance, keys under Shortcuts.
        </Text>
      }
    >
      <Section title={`${found().length} setting${found().length === 1 ? "" : "s"}`}>
        <SettingList defs={found()} />
      </Section>
    </If>
  );
}

function NavButton(props: { id: Page; title: string }) {
  const on = () => page() === props.id && query().trim() === "";
  return (
    <Button
      testID={`settings-page-${props.id}`}
      onPress={() => {
        query.set("");
        page.set(props.id);
      }}
      accessibilityLabel={props.title}
      accessibilityDescription={on() ? "Shown" : undefined}
      class="h-7 justify-center rounded-md px-2 transition-colors hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring"
      classList={{ "bg-accent": on() }}
    >
      <Text class="text-sm" classList={{ "text-foreground font-medium": on(), "text-muted-foreground": !on() }}>
        {props.title}
      </Text>
    </Button>
  );
}

export function SettingsWindow() {
  return (
    <Window
      id="settings"
      title="Settings"
      kind="dialog"
      parent="main"
      open={store.settingsOpen()}
      onOpenChange={({ open }) => {
        if (!open) takeUntaken();
        store.settingsOpen.set(open);
        if (!open) recording.set(null);
      }}
      defaultSize={{ width: 780, height: 620 }}
      minSize={{ width: 600, height: 380 }}
      // Escape cancels shortcut recording without closing Settings.
      closeOnEscape={false}
      restoreBounds
    >
      <View class="flex-1 flex-row bg-background">
        <View class="w-44 gap-0.5 border-r border-border bg-muted/40 p-2">
          <Input
            testID="settings-search"
            value={query()}
            onChange={({ value }) => query.set(value)}
            accessibilityLabel="Search the settings"
            placeholder="Search settings"
            class={`${fieldClass} mb-1.5`}
          />
          <Each of={PAGES}>{(p) => <NavButton id={p().id} title={p().title} />}</Each>
          <If when={!!store.personalSettingsPath()}>
            <View class="flex-1" />
            <TextButton
              testID="open-personal-settings"
              label={`Open ${displayName(store.personalSettingsPath())}`}
              hint={store.personalSettingsPath()}
              onPress={() => {
                takeUntaken();
                store.settingsOpen.set(false);
                store.openFile(store.personalSettingsPath());
              }}
            />
          </If>
        </View>
        <Scroll class="flex-1" contentClass="gap-5 p-4">
          <If when={settings.saveProblem() !== ""}>
            <Text testID="settings-save-error" class="px-1 text-xs text-destructive">{settings.saveProblem()}</Text>
          </If>
          {query().trim() !== "" ? <SearchResults /> : page() === "sync" ? <SyncSettings /> : page() === "shortcuts" ? <ShortcutsPage /> : page() === "json" ? <JsonPage /> : page() === "appearance" ? <AppearancePage /> : <GroupPage group={page() as SettingGroup} />}
        </Scroll>
      </View>
    </Window>
  );
}
