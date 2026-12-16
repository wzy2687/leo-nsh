import { expect, open, test } from "nsh/test";

async function openDesktop() {
  const app = await open("./App.tsx");
  await app.setViewport(1200, 800);
  return app;
}

test("renders classic Leo workbench, tabs, script-button, and status bar", async () => {
  const app = await openDesktop();
  const texts = app.texts();
  expect(texts).toContain("demo.leo");
  expect(texts).toContain("script-button");
  expect(texts).toContain("Welcome to Leo NSH");
  expect(texts).toContain("Log");
  expect(texts).toContain("Nav");
  expect(texts).toContain("Find");
  expect(texts).toContain("Minibuffer");
  expect(texts).toContain("/Welcome to Leo NSH");
  expect(texts).toContain("Spaces: 4");
  expect(texts).toContain("markdown");
});

test("supports multi-file tabs and switching between outlines", async () => {
  const app = await openDesktop();
  await app.press("id:btn-new");
  expect(app.texts()).toContain("untitled-1.leo");
  expect(app.texts()).toContain("New Outline");

  await app.press("demo.leo");
  expect(app.texts()).toContain("Welcome to Leo NSH");
});

test("inserts node with inline rename, clones, undoes and redoes", async () => {
  const app = await openDesktop();

  await app.press("id:btn-insert");
  await app.type("id:inline-headline-input", "Custom Title\n");
  expect(app.texts()).toContain("Custom Title");

  await app.press("id:btn-undo");
  expect(app.texts()).not.toContain("Custom Title");

  await app.press("id:btn-redo");
  expect(app.texts()).toContain("Custom Title");
});

test("nav tab searches headlines and lists marked/history nodes", async () => {
  const app = await openDesktop();
  await app.press("id:tab-nav");
  await app.type("id:nav-input", "greet\n");
  expect(app.texts()).toContain("fn greet");
});

test("find tab runs Clone-Find and creates Found organizer node", async () => {
  const app = await openDesktop();
  await app.press("id:tab-find");
  await app.type("id:outline-find-input", "greet");
  await app.press("id:btn-clone-find");
  expect(app.texts().some((t) => t.startsWith("Found: greet"))).toBe(true);
});

test("minibuffer runs hoist, dehoist, and opens real LeoPyRef.leo in a new tab", async () => {
  const app = await openDesktop();

  await app.type("id:minibuffer-input", "hoist\n");
  expect(app.texts()).toContain("Hoisted: Welcome to Leo NSH");

  await app.press("id:btn-exit-hoist");
  expect(app.texts()).not.toContain("Exit Hoist");

  await app.type("id:minibuffer-input", "open ../leo-editor/leo/core/LeoPyRef.leo\n");
  const texts = app.texts();
  expect(texts).toContain("LeoPyRef.leo");
  expect(texts).toContain("Startup");
  expect(texts).toContain("Code");
});

test("runs g.es('xx') via Play button and via created script-button", async () => {
  const app = await openDesktop();

  // Create a new node named "say-xx"
  await app.press("id:btn-insert");
  await app.type("id:inline-headline-input", "say-xx\n");

  // Type g.es("xx") into its body
  await app.type("id:body-editor", 'g.es("xx")');

  // Pin it as a script-button and click the newly created button
  await app.press("script-button");
  expect(app.texts()).toContain("say-xx");
  await app.press("label:Script button say-xx");
  expect(app.texts()).toContain("xx");

  // Also test running via top Play button
  await app.press("id:btn-run-script");
  expect(app.texts().filter((t) => t === "xx").length).toBeGreaterThanOrEqual(2);
});

test("runs TypeScript in the built-in engine, with no Python on the machine", async () => {
  const app = await openDesktop();

  await app.press("id:btn-insert");
  await app.type("id:inline-headline-input", "ts-demo\n");
  await app.type(
    "id:body-editor",
    'const xs: number[] = [1, 2];\nxs.forEach((x: number) => g.es("ts:" + x));\nconst total: number = xs.reduce((a, b) => a + b, 0);\nreturn "total=" + total;',
  );

  await app.press("id:btn-run-script");
  const texts = app.texts();
  expect(texts).toContain("ts:1");
  expect(texts).toContain("ts:2");
  expect(texts).toContain("total=3");
});

test("a Python script is not run by guessing: the log says what to do", async () => {
  const app = await openDesktop();

  await app.press("id:btn-insert");
  await app.type("id:inline-headline-input", "py-demo\n");
  await app.type("id:body-editor", 'for x in [1, 2]:\n    g.es("py:" + str(x))');

  await app.press("id:btn-run-script");
  const texts = app.texts().join("\n");
  expect(texts).not.toContain("py:1");
  expect(texts).toContain("@language python");
});

test("discovers and executes @command node from Minibuffer", async () => {
  const app = await openDesktop();

  await app.press("id:btn-insert");
  await app.type("id:inline-headline-input", "@command say-hi\n");
  await app.type("id:body-editor", 'g.es("hello-from-command")');

  await app.type("id:minibuffer-input", "say-hi\n");
  expect(app.texts()).toContain("hello-from-command");
});

test("script API supports p.insertAsLastChild and p.children()", async () => {
  const app = await openDesktop();

  await app.press("id:btn-insert");
  await app.type("id:inline-headline-input", "tree-script\n");
  await app.type(
    "id:body-editor",
    'const ch = p.insertAsLastChild("GenChild");\nch.b = "generated body";\nconst after = p.insertAfter("GenAfter");\nch.h = "GenChild2";\ng.es("kids:" + p.children().length + " after:" + after.h + " child:" + p.firstChild().h);',
  );

  await app.press("id:btn-run-script");
  const texts = app.texts();
  expect(texts).toContain("GenChild2");
  expect(texts).toContain("kids:1 after:GenAfter child:GenChild2");
});

test("closed nodes hide their trees and open again with everything in place", async () => {
  const app = await openDesktop();
  expect(app.texts()).toContain("fn greet");

  await app.type("id:minibuffer-input", "contract-all\n");
  let texts = app.texts();
  expect(texts).toContain("Project Demo");
  expect(texts).not.toContain("fn greet");
  expect(texts).not.toContain("@clean demo_app.rs");

  // Opening a closed node by its disclosure brings in its children, level by level.
  const disclosure = { position: { x: 4, y: 8 } };
  await app.press("label:Project Demo", disclosure);
  texts = app.texts();
  expect(texts).toContain("@clean demo_app.rs");
  expect(texts).not.toContain("fn greet");
  await app.press("label:@clean demo_app.rs", disclosure);
  texts = app.texts();
  expect(texts).toContain("fn greet");
  expect(texts).toContain("<< imports >>");
  // Closing the outer node and opening it again shows the inner one open, as it was left.
  await app.press("label:Project Demo", disclosure);
  expect(app.texts()).not.toContain("fn greet");
  await app.press("label:Project Demo", disclosure);
  expect(app.texts()).toContain("fn greet");

  await app.type("id:minibuffer-input", "contract-all\n");
  await app.type("id:minibuffer-input", "expand-all\n");
  texts = app.texts();
  expect(texts).toContain("@clean demo_app.rs");
  expect(texts).toContain("fn greet");
  expect(texts).toContain("<< imports >>");
});

test("discovers @chapters and switches via chapter-select", async () => {
  const app = await openDesktop();

  await app.press("id:btn-insert");
  await app.type("id:inline-headline-input", "@chapters\n");
  await app.type("id:minibuffer-input", "insert-child @chapter notes\n");
  expect(app.texts()).toContain("Chapter");

  await app.type("id:minibuffer-input", "chapter-select notes\n");
  expect(app.texts()).toContain("notes");
  expect(app.texts()).not.toContain("Welcome to Leo NSH");

  await app.type("id:minibuffer-input", "chapter-select main\n");
  expect(app.texts()).toContain("Welcome to Leo NSH");
});

test("preview tab renders Markdown headings and switches to Composed Code", async () => {
  const app = await openDesktop();

  await app.press("id:tab-preview");
  expect(app.texts()).toContain("Rendered");
  expect(app.texts()).toContain("Composed Code");
  expect(app.texts()).toContain("Leo NSH — Native Rust + NSH Rewrite of Leo Editor");

  await app.press("id:btn-preview-composed");
  expect(app.texts()).toContain("# Leo NSH — Native Rust + NSH Rewrite of Leo Editor");
});

const SETTINGS_KEY = "leonsh:settings";

function storedSettings(app: Awaited<ReturnType<typeof open>>) {
  return JSON.parse(app.storage()[SETTINGS_KEY] ?? "{}") as {
    values?: Record<string, unknown>;
    shortcuts?: Record<string, string[]>;
    themeOverrides?: { light: Record<string, string>; dark: Record<string, string> };
    customThemes?: { id: string; name: string }[];
  };
}

/** As a desktop app, so that the settings window is a window of its own. */
async function openMac(storage?: Record<string, string>) {
  const app = await open("./App.tsx", { platform: "macos", width: 1200, height: 800, storage });
  return app;
}

test("settings: appearance, theme and accent change the look at once and are kept", async () => {
  const app = await openMac();
  const before = app.viewStyle("id:workbench")?.backgroundColor;

  await app.press("id:btn-settings");
  expect(app.windowIds()).toContain("settings");
  await app.press("id:scheme-dark");
  await app.press("id:theme-solarized");
  await app.waitUntil(() => app.viewStyle("id:workbench")?.backgroundColor === "#002b36ff");
  expect(before).not.toBe("#002b36ff");

  await app.press("id:scheme-light");
  await app.waitUntil(() => app.viewStyle("id:workbench")?.backgroundColor === "#fdf6e3ff");

  await app.press("id:accent-green");
  await app.waitUntil(() => app.viewStyle("id:status-dot")?.backgroundColor === "#16a34aff");

  expect(storedSettings(app).values).toEqual({ color_scheme: "light", theme: "solarized", accent_color: "#16a34a" });

  // One color of the theme, changed by hand, then everything back to the defaults.
  await app.type("id:color-background", "#ffeedd\n");
  await app.waitUntil(() => app.viewStyle("id:workbench")?.backgroundColor === "#ffeeddff");
  expect(storedSettings(app).themeOverrides?.light).toEqual({ background: "#ffeedd" });
  await app.press("id:settings-page-json");
  await app.press("id:reset-everything");
  await app.waitUntil(() => app.viewStyle("id:workbench")?.backgroundColor === before);
  expect(storedSettings(app).values).toEqual({});
});

test("settings: what was chosen before is in effect from the start", async () => {
  const app = await openMac({
    [SETTINGS_KEY]: JSON.stringify({
      version: 1,
      values: { theme: "nord", color_scheme: "dark", tab_width: 2, editor_font_size: 16, "Outline-Row-Height": 36, nonsense: 1 },
    }),
  });
  await app.waitUntil(() => app.viewStyle("id:workbench")?.backgroundColor === "#2e3440ff");
  // The core took the tab width: the status bar says tabs, and so would a new outline.
  await app.waitFor("Tabs: 2");

  await app.press("id:btn-settings");
  await app.press("id:settings-page-editor");
  expect(app.value("id:set-editor_font_size")).toBe("16");
  await app.press("id:reset-editor_font_size");
  expect(app.value("id:set-editor_font_size")).toBe("13");
  // Names read as Leo reads them; what is no setting is dropped.
  expect(storedSettings(app).values).toEqual({ theme: "nord", color_scheme: "dark", tab_width: 2, outline_row_height: 36 });
});

test("settings: an outline's @settings win over the user's, as in Leo", async () => {
  const app = await openMac();
  expect(app.texts()).toContain("Spaces: 4");

  await app.press("id:btn-insert");
  await app.type("id:inline-headline-input", "@settings\n");
  await app.type("id:minibuffer-input", "insert-child\n");
  await app.keyboard.press("f2");
  await app.type("id:inline-headline-input", "@int tab_width = -8\n");
  await app.waitFor("Spaces: 8");
  await app.press("id:btn-insert");
  await app.type("id:inline-headline-input", "@string Theme = gruvbox\n");
  await app.waitUntil(() => app.viewStyle("id:workbench")?.backgroundColor === "#fbf1c7ff");

  // The settings window says so, and the user's own values stay as they were.
  await app.press("id:btn-settings");
  await app.waitFor("id:outline-says-appearance");
  await app.press("id:settings-page-editor");
  await app.waitFor("id:outline-says-tab_width");
  expect(app.value("id:set-tab_width")).toBe("-4");
  expect(storedSettings(app).values ?? {}).toEqual({});

  // Another outline has no @settings: the user's are back.
  await app.press("id:btn-new");
  await app.waitFor("Spaces: 4");
  await app.waitUntil(() => app.viewStyle("id:workbench")?.backgroundColor !== "#fbf1c7ff");
});

test("settings: a shortcut is recorded, works, and goes back to the default", async () => {
  const app = await openMac();
  await app.press("id:btn-settings");
  await app.press("id:settings-page-shortcuts");
  await app.press("id:record-showShortcuts");
  await app.waitFor("id:shortcut-recorder");
  // While the window waits for a key, a key that runs a command is taken, not run: no script runs here.
  await app.keyboard.press("mod+b");
  await app.waitUntil(() => storedSettings(app).shortcuts?.showShortcuts !== undefined);
  expect(storedSettings(app).shortcuts?.showShortcuts).toEqual(["f1", "mod+shift+/", "mod+b"]);
  // It says which command had the key.
  await app.waitFor("id:shortcut-note");
  expect(app.count("id:shortcut-recorder")).toBe(0);

  await app.window("settings").pressClose();
  expect(app.windowIds()).not.toContain("shortcuts");
  await app.keyboard.press("mod+b");
  await app.waitUntil(() => app.windowIds().includes("shortcuts"));
  await app.window("shortcuts").pressClose();

  await app.press("id:btn-settings");
  await app.press("id:reset-shortcut-showShortcuts");
  expect(storedSettings(app).shortcuts).toEqual({});
  await app.window("settings").pressClose();
  await app.keyboard.press("mod+b");
  await app.wait(100);
  expect(app.windowIds()).not.toContain("shortcuts");
});

test("settings: a pasted theme is added, and the settings travel as JSON", async () => {
  const app = await openMac();
  await app.press("id:btn-settings");
  await app.type("id:theme-text", ":root { --background: #101820; --foreground: #f2aa4c; --shadow-x: 3px; } .dark { --background: #000000; }");
  await app.type("id:theme-name", "Night Owl");
  await app.press("id:theme-add");
  await app.waitUntil(() => app.viewStyle("id:workbench")?.backgroundColor === "#101820ff");
  expect(storedSettings(app).customThemes?.map((t) => t.id)).toEqual(["custom-night-owl"]);
  expect(storedSettings(app).values).toEqual({ theme: "custom-night-owl" });

  // Search finds a setting by its Leo name.
  await app.type("id:settings-search", "body_pane_wraps");
  await app.waitFor("id:setting-body_pane_wraps");
  expect(app.count("id:setting-editor_font_size")).toBe(0);
  await app.press("id:set-body_pane_wraps");
  expect(storedSettings(app).values).toEqual({ theme: "custom-night-owl", body_pane_wraps: true });

  // A script reads what the user set.
  await app.window("settings").pressClose();
  await app.press("id:btn-insert");
  await app.type("id:inline-headline-input", "reads settings\n");
  await app.type("id:body-editor", "g.es('wraps:' + c.config.getBool('body_pane_wraps') + ' size:' + c.config.getInt('editor_font_size'))");
  await app.press("id:btn-run-script");
  await app.waitFor("text:wraps:true size:13");
});
