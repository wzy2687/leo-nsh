import { colorScheme, computed, effect, platform, setColorScheme, setTheme, signal, Storage, untracked } from "nsh";
import { BUILT_IN_THEMES, composeTheme, DEFAULT_THEME, isHexColor, parseThemeText, type ThemeDef, type ThemeVars } from "./themes";

/**
 * The app's settings.
 *
 * A setting has a name written as Leo writes its own (`tab_width`, `body_pane_wraps`), a kind and a
 * default. Its value comes from, in this order:
 *
 * 1. the open outline's `@settings` tree (`@int editor_font_size = 15`), as in Leo, for the settings
 *    an outline may set;
 * 2. the personal outline, also edited through the settings window,
 * 3. the built-in default.
 *
 * Names compare as Leo's do: case, `-` and `_` do not count.
 */

export type SettingValue = string | number | boolean;
export type SettingKind = "bool" | "int" | "float" | "string" | "choice" | "color";
export type SettingGroup = "appearance" | "editor" | "outline" | "files";

export interface SettingDef {
  key: string;
  kind: SettingKind;
  default: SettingValue;
  group: SettingGroup;
  label: string;
  help?: string;
  choices?: { value: string; title: string }[];
  min?: number;
  max?: number;
  step?: number;
  placeholder?: string;
  /** The user's alone: an outline's `@settings` cannot set it (it names a program, or is about this machine). */
  userOnly?: boolean;
  /** Drawn by the page itself rather than as a row. */
  hidden?: boolean;
}

export const SETTING_GROUPS: { id: SettingGroup; title: string; note?: string }[] = [
  { id: "appearance", title: "Appearance" },
  { id: "editor", title: "Editor", note: "The body pane. @language, @tabwidth, @wrap and @nowrap in a node still decide for that node and its tree." },
  { id: "outline", title: "Outline" },
  { id: "files", title: "Files and scripts" },
];

const LANGUAGES = [
  "python", "javascript", "typescript", "rust", "go", "c", "cpp", "java", "kotlin", "swift", "csharp", "ruby", "php",
  "shell", "sql", "html", "css", "json", "yaml", "toml", "xml", "markdown", "rest", "latex", "lua", "perl",
];

export const SETTINGS: SettingDef[] = [
  // Appearance
  {
    key: "color_scheme", kind: "choice", default: "system", group: "appearance", label: "Appearance", hidden: true,
    choices: [{ value: "system", title: "System" }, { value: "light", title: "Light" }, { value: "dark", title: "Dark" }],
  },
  { key: "theme", kind: "string", default: DEFAULT_THEME, group: "appearance", label: "Theme", hidden: true },
  { key: "accent_color", kind: "color", default: "", group: "appearance", label: "Accent color", hidden: true },

  // Editor
  { key: "body_pane_wraps", kind: "bool", default: false, group: "editor", label: "Word wrap", help: "Wrap long lines to the body width without inserting line breaks. @wrap and @nowrap override this setting." },
  { key: "editor_font_family", kind: "string", default: "", group: "editor", label: "Font", help: "A font installed on this machine, such as Menlo, JetBrains Mono or Fira Code. Empty: Menlo on macOS, elsewhere the system's monospaced font.", placeholder: "Default monospaced" },
  { key: "editor_font_size", kind: "int", default: 13, min: 8, max: 40, group: "editor", label: "Font size", help: "In points." },
  { key: "editor_line_height", kind: "float", default: 1.55, min: 1, max: 3, step: 0.05, group: "editor", label: "Line height", help: "As a multiple of the font size." },
  { key: "editor_line_numbers", kind: "bool", default: true, group: "editor", label: "Line numbers" },
  { key: "tab_width", kind: "int", default: -4, min: -16, max: 16, group: "editor", label: "Tab width", help: "Leo's tab_width. Negative: indent with that many spaces. Positive: indent with tabs of that width. @tabwidth in a node wins." },
  {
    key: "target_language", kind: "choice", default: "", group: "editor", label: "Default language",
    help: "Leo's target_language: for nodes with no @language and no file extension above them.",
    choices: [{ value: "", title: "None (plain text)" }, ...LANGUAGES.map((l) => ({ value: l, title: l }))],
  },
  { key: "editor_syntax_highlighting", kind: "bool", default: true, group: "editor", label: "Syntax highlighting" },
  { key: "editor_active_line", kind: "bool", default: true, group: "editor", label: "Highlight the caret's line" },
  { key: "editor_indent_guides", kind: "bool", default: true, group: "editor", label: "Indentation guides" },
  { key: "editor_folding", kind: "bool", default: true, group: "editor", label: "Code folding" },
  { key: "editor_show_whitespace", kind: "bool", default: false, group: "editor", label: "Show spaces and tabs" },
  { key: "editor_rulers", kind: "string", default: "", group: "editor", label: "Rulers", help: "Columns to draw a line at, such as 80, 120.", placeholder: "None" },
  { key: "editor_auto_close", kind: "bool", default: true, group: "editor", label: "Close brackets and quotes as they are typed" },
  { key: "editor_auto_indent", kind: "bool", default: true, group: "editor", label: "Keep the indentation on a new line" },
  { key: "editor_scroll_beyond_last_line", kind: "bool", default: true, group: "editor", label: "Scroll past the last line" },

  // Outline
  { key: "outline_font_size", kind: "int", default: 14, min: 10, max: 24, group: "outline", label: "Headline size", help: "In points." },
  { key: "outline_row_height", kind: "int", default: 28, min: 20, max: 48, group: "outline", label: "Row height", help: "In points." },
  { key: "outline_indent", kind: "int", default: 16, min: 8, max: 40, group: "outline", label: "Indentation per level", help: "In points." },
  { key: "outline_show_icons", kind: "bool", default: true, group: "outline", label: "Node icon boxes", help: "An orange C indicates a clone, a blue square indicates body text, and a red border indicates a marked node." },

  // Files and scripts
  { key: "restore_session", kind: "bool", default: true, group: "files", label: "Reopen the outlines of the last session at start", userOnly: true },
  { key: "check_external_changes", kind: "bool", default: true, group: "files", label: "Ask to reload files changed outside the app", help: "Checked when the window comes to the front. Save always checks.", userOnly: true },
  {
    key: "gnx-kind", kind: "choice", default: "uuid", group: "files", label: "New node IDs (GNX)",
    help: "UUID v4 lets different computers create nodes independently. Existing IDs stay unchanged. Clones share the original ID.",
    choices: [{ value: "uuid", title: "UUID v4" }, { value: "none", title: "Leo ID + timestamp" }],
  },
  { key: "leo_id", kind: "string", default: "", group: "files", label: "Leo ID", help: "Prefix for the Leo ID + timestamp format. Leave empty to use LEOID or the login name. Three characters or more, no blanks, dots or commas.", placeholder: "LEOID or login name", userOnly: true },
  { key: "python_path", kind: "string", default: "", group: "files", label: "Python for @language python scripts", help: "Scripts are JavaScript or TypeScript and need nothing installed. A node that says @language python is handed to this program.", placeholder: "python3", userOnly: true },
];

const BY_KEY = new Map(SETTINGS.map((d) => [d.key, d]));

/** A name as Leo compares setting names. The Rust core does the same (`canonical_setting_name`). */
export function canonicalName(name: string): string {
  return name.replace(/[-_\s]/g, "").toLowerCase();
}

const BY_CANONICAL = new Map(SETTINGS.map((d) => [canonicalName(d.key), d]));

/** `raw` as a value of `def`'s kind, or `undefined` when it is not one. */
function coerce(def: SettingDef, raw: unknown): SettingValue | undefined {
  switch (def.kind) {
    case "bool": {
      if (typeof raw === "boolean") return raw;
      const t = String(raw).trim().toLowerCase();
      if (["true", "1", "yes", "on"].includes(t)) return true;
      if (["false", "0", "no", "off"].includes(t)) return false;
      return undefined;
    }
    case "int":
    case "float": {
      if (typeof raw === "boolean" || raw === null || raw === undefined || String(raw).trim() === "") return undefined;
      let n = typeof raw === "number" ? raw : Number(String(raw).trim());
      if (!Number.isFinite(n)) return undefined;
      if (def.kind === "int") n = Math.round(n);
      if (def.min !== undefined) n = Math.max(def.min, n);
      if (def.max !== undefined) n = Math.min(def.max, n);
      // Leo: a tab width of 0 means nothing.
      if (def.key === "tab_width" && n === 0) return undefined;
      return def.kind === "float" ? Math.round(n * 100) / 100 : n;
    }
    case "choice": {
      const t = String(raw).trim();
      if (def.key === "gnx-kind" && t.toLowerCase() === "legacy") return "none";
      const hit = def.choices?.find((c) => c.value.toLowerCase() === t.toLowerCase());
      return hit ? hit.value : undefined;
    }
    case "color": {
      const t = String(raw).trim();
      return t === "" || isHexColor(t) ? t.toLowerCase() : undefined;
    }
    case "string":
      return typeof raw === "string" ? raw : typeof raw === "number" ? String(raw) : undefined;
  }
}

export interface CustomTheme {
  id: string;
  name: string;
  light: ThemeVars;
  dark: ThemeVars;
}

interface Stored {
  version: 1;
  /** Only what differs from the defaults. */
  values: Record<string, SettingValue>;
  /** Shortcuts the user changed: a command's keystrokes, in place of its defaults. */
  shortcuts: Record<string, string[]>;
  /** Colors the user changed over the theme, for each appearance. */
  themeOverrides: { light: Record<string, string>; dark: Record<string, string> };
  customThemes: CustomTheme[];
}

const STORAGE_KEY = "leonsh:settings";

function empty(): Stored {
  return { version: 1, values: {}, shortcuts: {}, themeOverrides: { light: {}, dark: {} }, customThemes: [] };
}

function stringMap(raw: unknown): Record<string, string> {
  const out: Record<string, string> = {};
  if (raw && typeof raw === "object") {
    for (const [k, v] of Object.entries(raw as Record<string, unknown>)) {
      if (typeof v === "string" && v.trim() !== "") out[k] = v.trim();
    }
  }
  return out;
}

function varMap(raw: unknown): ThemeVars {
  const out: ThemeVars = {};
  if (raw && typeof raw === "object") {
    for (const [k, v] of Object.entries(raw as Record<string, unknown>)) {
      if ((typeof v === "string" && v.trim() !== "") || (typeof v === "number" && Number.isFinite(v))) out[k] = v;
    }
  }
  return out;
}

/** Reads what was stored (or pasted), keeping what is valid and dropping the rest. */
function normalize(raw: unknown): Stored {
  const out = empty();
  if (!raw || typeof raw !== "object") return out;
  const src = raw as Record<string, unknown>;
  const values = (src.values && typeof src.values === "object" ? src.values : {}) as Record<string, unknown>;
  for (const [name, value] of Object.entries(values)) {
    const def = BY_CANONICAL.get(canonicalName(name));
    if (!def) continue;
    const v = coerce(def, value);
    if (v !== undefined && v !== def.default) out.values[def.key] = v;
  }
  if (src.shortcuts && typeof src.shortcuts === "object") {
    for (const [name, keys] of Object.entries(src.shortcuts as Record<string, unknown>)) {
      if (Array.isArray(keys)) out.shortcuts[name] = keys.filter((k): k is string => typeof k === "string" && k.trim() !== "");
    }
  }
  const overrides = (src.themeOverrides ?? {}) as Record<string, unknown>;
  out.themeOverrides = { light: stringMap(overrides.light), dark: stringMap(overrides.dark) };
  if (Array.isArray(src.customThemes)) {
    for (const t of src.customThemes as Record<string, unknown>[]) {
      if (!t || typeof t.id !== "string" || typeof t.name !== "string") continue;
      out.customThemes.push({ id: t.id, name: t.name, light: varMap(t.light), dark: varMap(t.dark) });
    }
  }
  return out;
}

/**
 * Settings Leo Editor has under the same names. In Leo Editor's settings file they are Leo
 * Editor's: they do not show that LeoNSH ever kept its settings there.
 */
const LEO_EDITOR_NAMES = new Set(["tab_width", "target_language", "body_pane_wraps", "gnx-kind"]);

const stored = signal<Stored>(empty());
const saveProblem = signal("");
type PersonalWriter = (edits: string, next: Stored) => string;
let writePersonal: PersonalWriter;
/** The open outline's `@settings`: canonical name to the value as written. */
const outline = signal<Record<string, string>>({});
const ready = signal(false);
/** Why the theme last asked for could not be shown; empty when it could. */
const themeProblem = signal("");

let resolveLoaded: () => void = () => {};
const loaded = new Promise<void>((resolve) => {
  resolveLoaded = resolve;
});

// Only send settings the user touched. A reset writes the built-in value so
// an older duplicate cannot take effect and any body and children survive.
function change(update: (s: Stored) => Stored): boolean {
  const before = stored();
  const next = update(before);
  const edits: { name: string; kind: string; value: string }[] = [];
  for (const d of SETTINGS) {
    if (before.values[d.key] === next.values[d.key]) continue;
    const v = next.values[d.key] ?? d.default;
    edits.push({
      name: d.key,
      kind: d.kind === "choice" ? "string" : d.kind,
      value: typeof v === "boolean" ? (v ? "True" : "False") : String(v),
    });
  }
  for (const name of ["shortcuts", "themeOverrides", "customThemes"] as const) {
    if (before[name] === next[name]) continue;
    const value = JSON.stringify(next[name]);
    if (value !== JSON.stringify(before[name])) edits.push({ name, kind: "data", value });
  }
  if (!edits.length) return true;
  const error = writePersonal(JSON.stringify(edits), next);
  saveProblem.set(error);
  if (error) return false;
  // The native writer may already have reloaded other changes from disk.
  if (stored() === before) stored.set(next);
  return true;
}

function def(key: string): SettingDef {
  const d = BY_KEY.get(key);
  if (!d) throw new Error(`unknown setting: ${key}`);
  return d;
}

/** What the open outline's `@settings` say for `key`, when it may say and the value reads. */
function outlineValue(key: string): SettingValue | undefined {
  const d = def(key);
  if (d.userOnly) return undefined;
  const raw = outline()[canonicalName(key)];
  return raw === undefined ? undefined : coerce(d, raw);
}

/** The user's own value: what the settings window shows and changes. */
function userValue(key: string): SettingValue {
  const v = stored().values[key];
  return v ?? def(key).default;
}

/** The value in effect. */
function get(key: string): SettingValue {
  return outlineValue(key) ?? userValue(key);
}

const themes = computed<ThemeDef[]>(() => [
  ...BUILT_IN_THEMES,
  ...stored().customThemes.map((t) => ({ ...t, custom: true })),
]);

function themeById(id: string): ThemeDef | undefined {
  return themes().find((t) => t.id === id);
}

function currentTheme() {
  return composeTheme(themeById(String(get("theme"))) ?? BUILT_IN_THEMES[0], String(get("accent_color")), stored().themeOverrides);
}

/** Shows `theme`; says why when the runtime cannot read one of its values. */
function show(theme: ReturnType<typeof composeTheme>): string {
  try {
    setTheme(theme);
    return "";
  } catch (e) {
    return e instanceof Error ? e.message : String(e);
  }
}

/**
 * The font the editors draw in: the one set (`editor_font_family`), else Menlo on macOS, else the
 * system's monospaced font (`null`).
 *
 * Not the system's font on macOS: nsh (0.10.1) draws a row in the app's language and measures a
 * character's width in the system's, and with the system font's Chinese fallback a full-width mark
 * such as （ ， 。 is then measured narrower than it is drawn. The caret, the selection and a click
 * are half a character off after each such mark. Menlo's fallback gives these marks one width.
 */
export function editorFontFamily(): string | null {
  return settings.str("editor_font_family").trim() || (platform.os === "macos" ? "Menlo" : null);
}

export const settings = {
  ready,
  loaded,
  themes,
  themeProblem,
  storageKey: STORAGE_KEY,

  def,
  get,
  userValue,
  outlineValue,
  bool: (key: string) => get(key) === true,
  num: (key: string) => Number(get(key)),
  str: (key: string) => String(get(key)),

  /** Whether the user's value is the default. */
  isDefault: (key: string) => stored().values[key] === undefined,

  /** Sets the user's value; one that is no value of the setting's kind is ignored. */
  set(key: string, value: unknown) {
    const d = def(key);
    const v = coerce(d, value);
    if (v === undefined) return false;
    return change((s) => {
      const values = { ...s.values };
      if (v === d.default) delete values[key];
      else values[key] = v;
      return { ...s, values };
    });
  },

  reset(key: string) {
    change((s) => {
      const values = { ...s.values };
      delete values[key];
      return { ...s, values };
    });
  },

  /** Back to the defaults: values, shortcuts and colors. Themes the user added stay. */
  resetAll() {
    change((s) => ({ ...empty(), customThemes: s.customThemes }));
  },

  saveProblem,

  connectPersonalSettings(writer: PersonalWriter) {
    writePersonal = writer;
  },

  reloadPersonalSettings(raw: unknown) {
    stored.set(normalize(raw));
    saveProblem.set("");
  },

  /**
   * Takes over what an earlier build of LeoNSH kept in Leo Editor's settings file (`raw`, in the
   * shape of the personal file's JSON), into the personal file. Those builds read and wrote that
   * file; this one has a file of its own, which starts empty. Returns how many settings were taken.
   *
   * Nothing is taken unless the file holds a setting only LeoNSH has (a theme, a font, shortcuts):
   * without one it is Leo Editor's file as Leo Editor left it, and its tab width is not ours.
   * What the personal file already says stays.
   */
  adoptEarlier(raw: unknown): number {
    const old = normalize(raw);
    const data =
      Object.keys(old.shortcuts).length + Object.keys(old.themeOverrides.light).length +
      Object.keys(old.themeOverrides.dark).length + old.customThemes.length;
    if (!data && !Object.keys(old.values).some((key) => !LEO_EDITOR_NAMES.has(key))) return 0;
    const before = stored();
    const taken = Object.keys(old.values).filter((key) => before.values[key] === undefined);
    const ok = change((s) => ({
      ...s,
      values: { ...old.values, ...s.values },
      shortcuts: { ...old.shortcuts, ...s.shortcuts },
      themeOverrides: {
        light: { ...old.themeOverrides.light, ...s.themeOverrides.light },
        dark: { ...old.themeOverrides.dark, ...s.themeOverrides.dark },
      },
      customThemes: [...old.customThemes.filter((t) => !s.customThemes.some((u) => u.id === t.id)), ...s.customThemes],
    }));
    return ok ? taken.length + data : 0;
  },

  /** The `@settings` of the outline that is open (the store passes them on as they change). */
  setOutlineSettings(values: Record<string, string>) {
    const now = outline();
    const keys = Object.keys(values);
    if (keys.length === Object.keys(now).length && keys.every((k) => now[k] === values[k])) return;
    outline.set(values);
  },

  /** Every user value by name, as the core takes them: it uses a few and scripts read all (`c.config`). */
  coreJson: computed(() => {
    const out: Record<string, SettingValue> = {};
    for (const d of SETTINGS) out[d.key] = userValue(d.key);
    return JSON.stringify(out);
  }),

  // ---- Shortcuts ----
  shortcutOverrides: computed(() => stored().shortcuts),
  setShortcut(name: string, keys: string[] | null) {
    change((s) => {
      const shortcuts = { ...s.shortcuts };
      if (keys === null) delete shortcuts[name];
      else shortcuts[name] = [...new Set(keys)];
      return { ...s, shortcuts };
    });
  },
  resetShortcuts() {
    change((s) => ({ ...s, shortcuts: {} }));
  },

  // ---- Theme ----
  themeOverrides: computed(() => stored().themeOverrides),
  /** Changes whenever the colors shown change: the theme, the accent, a color of the user's, the appearance. */
  lookKey: computed(() => `${colorScheme()}|${JSON.stringify(currentTheme())}`),

  /** Sets one color of the theme for one appearance (`null`: the theme's own again). Says why if it is no color. */
  setThemeColor(scheme: "light" | "dark", token: string, value: string | null): string {
    const now = stored().themeOverrides;
    const side = { ...now[scheme] };
    if (value === null || value.trim() === "") delete side[token];
    else side[token] = value.trim();
    const next = { ...now, [scheme]: side };
    const problem = show(composeTheme(themeById(String(get("theme"))) ?? BUILT_IN_THEMES[0], String(get("accent_color")), next));
    if (problem) {
      show(currentTheme());
      return problem;
    }
    if (!change((s) => ({ ...s, themeOverrides: next }))) {
      show(currentTheme());
      return saveProblem();
    }
    return "";
  },

  resetThemeColors() {
    change((s) => ({ ...s, themeOverrides: { light: {}, dark: {} } }));
  },

  /** Adds a theme from pasted shadcn/ui JSON or CSS and chooses it. Gives the problem, or "" when it was added. */
  addTheme(name: string, text: string): string {
    const title = name.trim();
    if (!title) return "Give the theme a name.";
    const parsed = parseThemeText(text);
    if (typeof parsed === "string") return parsed;
    // A theme added again under its name replaces itself; another name never takes its place,
    // whatever is left of the names when they are made into ids (nothing, of a name in Chinese).
    const themes = stored().customThemes;
    const same = themes.find((t) => t.name === title);
    const slug = title.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "theme";
    let id = same?.id ?? `custom-${slug}`;
    for (let n = 2; !same && themes.some((t) => t.id === id); n++) id = `custom-${slug}-${n}`;
    const problem = show({ cssVars: parsed });
    if (problem) {
      show(currentTheme());
      return problem;
    }
    if (!change((s) => ({
      ...s,
      customThemes: [...s.customThemes.filter((t) => t.id !== id), { id, name: title, ...parsed }],
      values: { ...s.values, theme: id },
    }))) {
      show(currentTheme());
      return saveProblem();
    }
    return "";
  },

  removeTheme(id: string) {
    change((s) => {
      const values = { ...s.values };
      if (values.theme === id) delete values.theme;
      return { ...s, values, customThemes: s.customThemes.filter((t) => t.id !== id) };
    });
  },

  // ---- As text ----
  /** Everything the user set, as JSON: to keep, to edit by hand, to carry to another machine. */
  exportJson(): string {
    return JSON.stringify(stored(), null, 2);
  },

  /** Takes settings from JSON in place of the current ones: whether they were taken, and what to say about it. */
  importJson(text: string): { taken: boolean; note: string } {
    let raw: unknown;
    try {
      raw = JSON.parse(text);
    } catch (e) {
      return { taken: false, note: `Not valid JSON: ${e instanceof Error ? e.message : String(e)}` };
    }
    const isMap = (v: unknown) => v !== null && typeof v === "object" && !Array.isArray(v);
    if (!isMap(raw)) return { taken: false, note: "Settings are a JSON object." };
    const src = raw as Record<string, unknown>;
    for (const part of ["values", "shortcuts", "themeOverrides"]) {
      if (src[part] !== undefined && !isMap(src[part])) return { taken: false, note: `"${part}" is a JSON object.` };
    }
    if (src.customThemes !== undefined && !Array.isArray(src.customThemes)) return { taken: false, note: '"customThemes" is a JSON array.' };
    const unknown = Object.keys((src.values ?? {}) as object).filter((k) => !BY_CANONICAL.has(canonicalName(k)));
    if (!change(() => normalize(raw))) return { taken: false, note: saveProblem() };
    return { taken: true, note: unknown.length > 0 ? `Taken. Not settings, left out: ${unknown.join(", ")}` : "" };
  },

  async load() {
    try {
      const raw = await Storage.getItem(STORAGE_KEY);
      if (raw) {
        // One-time migration. Old UI settings used to override the personal file.
        const legacy = JSON.parse(raw) as Stored;
        if (legacy.version !== 1) throw new Error("Unrecognized settings version");
        const migrated = change((s) => {
          const old = normalize(legacy);
          const values = { ...s.values };
          for (const [key, value] of Object.entries(legacy.values ?? {})) {
            const d = BY_CANONICAL.get(canonicalName(key));
            if (!d || coerce(d, value) === undefined) continue;
            if (old.values[d.key] === undefined) delete values[d.key];
            else values[d.key] = old.values[d.key];
          }
          return {
            ...s, values,
            shortcuts: { ...s.shortcuts, ...old.shortcuts },
            themeOverrides: {
              light: { ...s.themeOverrides.light, ...old.themeOverrides.light },
              dark: { ...s.themeOverrides.dark, ...old.themeOverrides.dark },
            },
            customThemes: [...s.customThemes.filter((t) => !old.customThemes.some((u) => t.id === u.id)), ...old.customThemes],
          };
        });
        if (migrated) await Storage.removeItem(STORAGE_KEY);
      }
    } catch (e) {
      saveProblem.set("Could not migrate previous settings. " + String(e));
    }
    ready.set(true);
    resolveLoaded();
  },
};

/**
 * Keeps the look in step with the settings. Call once, where the app renders.
 * (What the core and the views use, they read from `settings` themselves.)
 */
export function installSettings() {
  void settings.load();
  effect(() => {
    const scheme = settings.str("color_scheme");
    setColorScheme(scheme === "light" || scheme === "dark" ? scheme : "system");
  });
  effect(() => {
    const theme = currentTheme();
    untracked(() => themeProblem.set(show(theme)));
  });
}

/** The appearance shown now, for the pages that edit one side of a theme. */
export const shownScheme = colorScheme;
