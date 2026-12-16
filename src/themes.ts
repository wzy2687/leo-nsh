import type { Theme } from "nsh";

/** The colors a theme is made from; `vars` spreads them over the design tokens. */
interface Palette {
  bg: string;
  fg: string;
  /** Popovers, menus and cards. */
  surface: string;
  /** Bars, the gutter, tab strips. */
  muted: string;
  mutedFg: string;
  border: string;
  primary: string;
  primaryFg: string;
  /** What is under the pointer, and selected rows. */
  accent: string;
  destructive: string;
}

export type ThemeVars = Record<string, string | number>;

function vars(p: Palette): ThemeVars {
  return {
    background: p.bg,
    foreground: p.fg,
    card: p.surface,
    "card-foreground": p.fg,
    popover: p.surface,
    "popover-foreground": p.fg,
    primary: p.primary,
    "primary-foreground": p.primaryFg,
    secondary: p.muted,
    "secondary-foreground": p.fg,
    muted: p.muted,
    "muted-foreground": p.mutedFg,
    accent: p.accent,
    "accent-foreground": p.fg,
    destructive: p.destructive,
    border: p.border,
    input: p.border,
    ring: p.primary,
    sidebar: p.muted,
    "sidebar-foreground": p.fg,
    "sidebar-primary": p.primary,
    "sidebar-primary-foreground": p.primaryFg,
    "sidebar-accent": p.accent,
    "sidebar-accent-foreground": p.fg,
    "sidebar-border": p.border,
    "sidebar-ring": p.primary,
  };
}

export interface ThemeDef {
  id: string;
  name: string;
  /** Its colors in each appearance; none for the look the app is built with. */
  light: ThemeVars;
  dark: ThemeVars;
  /** One the user added. */
  custom?: boolean;
}

function theme(id: string, name: string, light: Palette, dark: Palette): ThemeDef {
  return { id, name, light: vars(light), dark: vars(dark) };
}

export const DEFAULT_THEME = "default";

/** The themes that come with the app. Each has a light and a dark side, so each follows the appearance. */
export const BUILT_IN_THEMES: ThemeDef[] = [
  { id: DEFAULT_THEME, name: "Neutral", light: {}, dark: {} },
  theme(
    "leo",
    "Leo",
    { bg: "#fdf5e6", fg: "#1f1b16", surface: "#fffaf0", muted: "#f1e8d6", mutedFg: "#6b6253", border: "#d9cdb6", primary: "#a0522d", primaryFg: "#ffffff", accent: "#eadfc8", destructive: "#c0392b" },
    { bg: "#1e1d1a", fg: "#e6e0d4", surface: "#262521", muted: "#2c2b26", mutedFg: "#a39c8d", border: "#3f3c35", primary: "#e0a458", primaryFg: "#1e1d1a", accent: "#37342d", destructive: "#e5645a" },
  ),
  theme(
    "solarized",
    "Solarized",
    { bg: "#fdf6e3", fg: "#586e75", surface: "#fcf4dc", muted: "#eee8d5", mutedFg: "#839496", border: "#ddd6c1", primary: "#268bd2", primaryFg: "#fdf6e3", accent: "#e8e1cb", destructive: "#dc322f" },
    { bg: "#002b36", fg: "#93a1a1", surface: "#073642", muted: "#073642", mutedFg: "#6c8188", border: "#0e4753", primary: "#268bd2", primaryFg: "#fdf6e3", accent: "#0b4452", destructive: "#dc322f" },
  ),
  theme(
    "nord",
    "Nord",
    { bg: "#eceff4", fg: "#2e3440", surface: "#f4f6fa", muted: "#e5e9f0", mutedFg: "#5b6578", border: "#d3d9e4", primary: "#5e81ac", primaryFg: "#ffffff", accent: "#d8dee9", destructive: "#bf616a" },
    { bg: "#2e3440", fg: "#d8dee9", surface: "#3b4252", muted: "#3b4252", mutedFg: "#9aa5b9", border: "#434c5e", primary: "#88c0d0", primaryFg: "#2e3440", accent: "#434c5e", destructive: "#bf616a" },
  ),
  theme(
    "github",
    "GitHub",
    { bg: "#ffffff", fg: "#1f2328", surface: "#ffffff", muted: "#f6f8fa", mutedFg: "#656d76", border: "#d0d7de", primary: "#0969da", primaryFg: "#ffffff", accent: "#eaeef2", destructive: "#cf222e" },
    { bg: "#0d1117", fg: "#e6edf3", surface: "#161b22", muted: "#161b22", mutedFg: "#8b949e", border: "#30363d", primary: "#2f81f7", primaryFg: "#ffffff", accent: "#21262d", destructive: "#f85149" },
  ),
  theme(
    "gruvbox",
    "Gruvbox",
    { bg: "#fbf1c7", fg: "#3c3836", surface: "#f9f5d7", muted: "#ebdbb2", mutedFg: "#7c6f64", border: "#d5c4a1", primary: "#af3a03", primaryFg: "#fbf1c7", accent: "#e3d2a7", destructive: "#cc241d" },
    { bg: "#282828", fg: "#ebdbb2", surface: "#32302f", muted: "#3c3836", mutedFg: "#a89984", border: "#504945", primary: "#fe8019", primaryFg: "#282828", accent: "#45403d", destructive: "#fb4934" },
  ),
  theme(
    "dracula",
    "Dracula",
    { bg: "#fffbeb", fg: "#1f1f1f", surface: "#fffdf5", muted: "#efeddc", mutedFg: "#6c664b", border: "#d9d5c0", primary: "#644ac9", primaryFg: "#ffffff", accent: "#e8e5d0", destructive: "#cb3a2a" },
    { bg: "#282a36", fg: "#f8f8f2", surface: "#21222c", muted: "#343746", mutedFg: "#a2a9c4", border: "#44475a", primary: "#bd93f9", primaryFg: "#282a36", accent: "#44475a", destructive: "#ff5555" },
  ),
  theme(
    "one",
    "One",
    { bg: "#fafafa", fg: "#383a42", surface: "#ffffff", muted: "#f0f0f1", mutedFg: "#696c77", border: "#dbdbdc", primary: "#4078f2", primaryFg: "#ffffff", accent: "#e5e5e6", destructive: "#e45649" },
    { bg: "#282c34", fg: "#abb2bf", surface: "#21252b", muted: "#2c313a", mutedFg: "#7f848e", border: "#3e4451", primary: "#61afef", primaryFg: "#1e2227", accent: "#3a3f4b", destructive: "#e06c75" },
  ),
  theme(
    "catppuccin",
    "Catppuccin",
    { bg: "#eff1f5", fg: "#4c4f69", surface: "#e6e9ef", muted: "#e6e9ef", mutedFg: "#6c6f85", border: "#ccd0da", primary: "#8839ef", primaryFg: "#eff1f5", accent: "#dce0e8", destructive: "#d20f39" },
    { bg: "#1e1e2e", fg: "#cdd6f4", surface: "#181825", muted: "#313244", mutedFg: "#a6adc8", border: "#45475a", primary: "#cba6f7", primaryFg: "#1e1e2e", accent: "#3b3d52", destructive: "#f38ba8" },
  ),
  theme(
    "tokyo-night",
    "Tokyo Night",
    { bg: "#e1e2e7", fg: "#343b58", surface: "#e9e9ec", muted: "#d5d6db", mutedFg: "#5a6087", border: "#c4c8da", primary: "#2e7de9", primaryFg: "#ffffff", accent: "#cfd0d7", destructive: "#f52a65" },
    { bg: "#1a1b26", fg: "#c0caf5", surface: "#16161e", muted: "#24283b", mutedFg: "#8089b3", border: "#2f3549", primary: "#7aa2f7", primaryFg: "#1a1b26", accent: "#292e42", destructive: "#f7768e" },
  ),
  theme(
    "high-contrast",
    "High Contrast",
    { bg: "#ffffff", fg: "#000000", surface: "#ffffff", muted: "#f2f2f2", mutedFg: "#333333", border: "#000000", primary: "#0000cc", primaryFg: "#ffffff", accent: "#dbe7ff", destructive: "#b00020" },
    { bg: "#000000", fg: "#ffffff", surface: "#000000", muted: "#1a1a1a", mutedFg: "#d0d0d0", border: "#ffffff", primary: "#ffd400", primaryFg: "#000000", accent: "#2b2b2b", destructive: "#ff5a5a" },
  ),
];

/** Accent colors offered as one press. */
export const ACCENT_PRESETS: { name: string; color: string }[] = [
  { name: "Blue", color: "#2563eb" },
  { name: "Sky", color: "#0284c7" },
  { name: "Teal", color: "#0d9488" },
  { name: "Green", color: "#16a34a" },
  { name: "Amber", color: "#d97706" },
  { name: "Orange", color: "#ea580c" },
  { name: "Red", color: "#dc2626" },
  { name: "Pink", color: "#db2777" },
  { name: "Purple", color: "#7c3aed" },
];

/** The colors of a theme the settings window lets the user change one by one. */
export const EDITABLE_TOKENS: { name: string; does: string }[] = [
  { name: "background", does: "Window and body background" },
  { name: "foreground", does: "Text" },
  { name: "muted", does: "Bars, tab strips and the gutter" },
  { name: "muted-foreground", does: "Secondary text and icons" },
  { name: "border", does: "Lines between panes" },
  { name: "primary", does: "Accent: selection, switches, indicators" },
  { name: "primary-foreground", does: "Text on the accent" },
  { name: "accent", does: "Rows under the pointer" },
  { name: "popover", does: "Menus and popups" },
  { name: "popover-foreground", does: "Text in menus" },
  { name: "input", does: "Field borders" },
  { name: "ring", does: "Keyboard focus outline" },
  { name: "destructive", does: "Errors and marked nodes" },
];

/** Names a theme file may set: the design tokens, the corner radius and the font families. */
const KNOWN_VARS = new Set<string>([
  ...Object.keys(vars({ bg: "", fg: "", surface: "", muted: "", mutedFg: "", border: "", primary: "", primaryFg: "", accent: "", destructive: "" })),
  "chart-1",
  "chart-2",
  "chart-3",
  "chart-4",
  "chart-5",
  "radius",
  "font-sans",
  "font-mono",
  "font-serif",
]);

const HEX = /^#(?:[0-9a-f]{3}|[0-9a-f]{4}|[0-9a-f]{6}|[0-9a-f]{8})$/i;

export function isHexColor(text: string): boolean {
  return HEX.test(text.trim());
}

function channels(hex: string): [number, number, number] | null {
  const h = hex.trim().replace(/^#/, "");
  if (!/^[0-9a-f]+$/i.test(h)) return null;
  const full = h.length === 3 || h.length === 4 ? [...h.slice(0, 3)].map((c) => c + c).join("") : h.slice(0, 6);
  if (full.length !== 6) return null;
  return [parseInt(full.slice(0, 2), 16), parseInt(full.slice(2, 4), 16), parseInt(full.slice(4, 6), 16)];
}

/** Black or white, whichever reads better on `hex` (WCAG relative luminance). */
export function readableOn(hex: string): string {
  const rgb = channels(hex);
  if (!rgb) return "#ffffff";
  const [r, g, b] = rgb.map((v) => {
    const c = v / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  const luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  return luminance > 0.4 ? "#111111" : "#ffffff";
}

function cleanVars(raw: unknown): ThemeVars {
  const out: ThemeVars = {};
  if (!raw || typeof raw !== "object") return out;
  for (const [key, value] of Object.entries(raw as Record<string, unknown>)) {
    const name = key.replace(/^--/, "").trim();
    if (!KNOWN_VARS.has(name)) continue;
    if (typeof value === "string" && value.trim() !== "") out[name] = value.trim();
    else if (typeof value === "number" && Number.isFinite(value)) out[name] = value;
  }
  return out;
}

function cssBlock(css: string, selector: RegExp): ThemeVars {
  const out: Record<string, string> = {};
  // Comments are no part of the rules, and a rule's selector starts after the statement before
  // it: `@import "x.css"; :root { … }` and `/* Light */ :root { … }` are rules of `:root`.
  const blocks = css.replace(/\/\*[\s\S]*?\*\//g, " ").matchAll(/([^{}]+)\{([^{}]*)\}/g);
  for (const [, before, body] of blocks) {
    const head = before.slice(before.lastIndexOf(";") + 1);
    if (!selector.test(head.trim())) continue;
    for (const [, name, value] of body.matchAll(/--([\w-]+)\s*:\s*([^;]+);?/g)) {
      out[name] = value.trim();
    }
  }
  return cleanVars(out);
}

/**
 * Reads a theme someone pasted: shadcn/ui's `cssVars` JSON (`{ cssVars: { theme, light, dark } }`,
 * or `{ light, dark }`), or the CSS that shadcn's themes page and tweakcn give (`:root { --background: … }`
 * and `.dark { … }`). Gives its light and dark colors, or says why it could not be read. Names it
 * does not know (shadows, spacing) are left out.
 */
export function parseThemeText(text: string): { light: ThemeVars; dark: ThemeVars } | string {
  // A text field may have turned typed "--" into a dash and straight quotes into curly ones.
  const source = text
    .trim()
    .replace(/[\u2014\u2013]/g, "--")
    .replace(/[\u201c\u201d]/g, '"')
    .replace(/[\u2018\u2019]/g, "'");
  if (!source) return "Paste a theme first: shadcn/ui cssVars JSON, or CSS with :root and .dark blocks.";
  let light: ThemeVars = {};
  let dark: ThemeVars = {};
  if (source.startsWith("{")) {
    let json: unknown;
    try {
      json = JSON.parse(source);
    } catch (e) {
      return `Not valid JSON: ${e instanceof Error ? e.message : String(e)}`;
    }
    const root = json as Record<string, unknown>;
    const holder = (root.cssVars && typeof root.cssVars === "object" ? root.cssVars : root) as Record<string, unknown>;
    const shared = cleanVars(holder.theme);
    if (holder.light || holder.dark || holder.theme) {
      light = { ...shared, ...cleanVars(holder.light) };
      dark = { ...shared, ...cleanVars(holder.dark) };
    } else {
      light = cleanVars(holder);
    }
  } else {
    light = cssBlock(source, /(^|,\s*)(:root|html|body|\.light)$/);
    dark = cssBlock(source, /(^|,\s*)\.dark$/);
  }
  if (Object.keys(light).length === 0 && Object.keys(dark).length === 0) {
    return "No theme colors found. It needs names such as background, foreground and primary.";
  }
  // One side alone is a whole theme: the other appearance shows the same colors.
  if (Object.keys(light).length === 0) light = { ...dark };
  if (Object.keys(dark).length === 0) dark = { ...light };
  return { light, dark };
}

/** The theme to hand to `setTheme`: the chosen theme's colors, the accent over them, then the user's own colors. */
export function composeTheme(
  base: ThemeDef | undefined,
  accent: string,
  overrides: { light: Record<string, string>; dark: Record<string, string> },
): Theme | null {
  const light: ThemeVars = { ...(base?.light ?? {}) };
  const dark: ThemeVars = { ...(base?.dark ?? {}) };
  if (isHexColor(accent)) {
    const on = readableOn(accent);
    for (const side of [light, dark]) {
      side.primary = accent;
      side["primary-foreground"] = on;
      side.ring = accent;
      side["sidebar-primary"] = accent;
      side["sidebar-primary-foreground"] = on;
      side["sidebar-ring"] = accent;
    }
  }
  Object.assign(light, overrides.light);
  Object.assign(dark, overrides.dark);
  if (Object.keys(light).length === 0 && Object.keys(dark).length === 0) return null;
  return { cssVars: { light, dark } };
}
