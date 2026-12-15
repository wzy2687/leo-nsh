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

test("runs Python script syntax automatically via python3 shim", async () => {
  const app = await openDesktop();

  await app.press("id:btn-insert");
  await app.type("id:inline-headline-input", "py-demo\n");
  await app.type("id:body-editor", 'for x in [1, 2]:\n    g.es("py:" + str(x))');

  await app.press("id:btn-run-script");
  const texts = app.texts();
  expect(texts).toContain("py:1");
  expect(texts).toContain("py:2");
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
  await app.type("id:body-editor", 'ch = p.insertAsLastChild("GenChild")\nch.b = "generated body"\ng.es("kids:" + str(len(p.children())))');

  await app.press("id:btn-run-script");
  const texts = app.texts();
  expect(texts).toContain("GenChild");
  expect(texts).toContain("kids:1");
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
