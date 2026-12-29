import { expect, open, test } from "nsh/test";

async function openDesktop() {
  const app = await open("./TestApp.tsx");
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

test("workspace sync is opt-in and never follows an outline setting", async () => {
  const app = await openMac();
  const key = "leonsh:workspace-sync-v1";
  await app.type("id:minibuffer-input", "insert-node @settings\n");
  await app.type("id:minibuffer-input", "insert-child @bool sync-enabled = True\n");
  await app.type("id:minibuffer-input", "sync-now\n");
  await app.waitFor("text:Sync is off");
  await app.press("id:sync-settings");
  await app.waitFor("id:sync-root");
  expect(app.value("id:sync-server")).toBe("");
  expect(app.value("id:sync-root")).toBe("");
  await app.type("id:sync-root", "ln-pim-workspace");
  await app.type("id:sync-server", "http://127.0.0.1:1");
  await app.type("id:sync-token", "a".repeat(64));
  await app.press("id:sync-test");
  await app.waitUntil(() => app.texts().some(s => s.includes("Error")));
  await app.window("settings").pressClose();
  expect(app.storage()[key]).toBeUndefined();
  expect(app.texts()).toContain("Sync is off");
  await app.press("id:tab-log");
  await app.press("id:tab-sync");
  expect(app.count("id:sync-now")).toBe(0);
});

test("supports multi-file tabs and switching between outlines", async () => {
  const app = await openDesktop();
  await app.press("id:btn-new");
  expect(app.texts()).toContain("untitled-1.leo");
  expect(app.texts()).toContain("New Outline");

  await app.press("demo.leo");
  expect(app.texts()).toContain("Welcome to Leo NSH");
});

test("AI setup copies the local prompt once and follows the active tab until explicitly disabled", async () => {
  const key = "leonsh:ai-auto-connect";
  const app = await open("./TestApp.tsx", { platform: "windows", width: 1200, height: 800 });
  await app.type("id:minibuffer-input", "show-ai-setup\n");
  await app.waitFor("id:ai-copy-prompt");
  expect(app.texts()).toContain("Enable & Copy Prompt");
  expect(app.texts()).not.toContain("Disconnect AI");
  expect(app.storage()[key]).toBeUndefined();
  await app.press("id:ai-copy-prompt");
  await app.waitUntil(() => app.storage()[key] === "1" && !!app.clipboard());
  const prompt = app.clipboard()!;
  expect(prompt).toContain("ai-read.md");
  expect(prompt).toContain("LeoNSH Skill");
  expect(prompt).toContain("context");
  expect(prompt).not.toContain("demo.leo");
  expect(/^(?:[a-zA-Z]:[\\/]|\/|\\\\).*ai-read\.md$/m.test(prompt)).toBe(true);
  await app.waitFor("text:Copy Prompt");
  await app.window("ai-setup").pressClose();
  await app.waitFor("id:disconnect-ai");
  await app.press("id:btn-new");
  await app.waitFor("id:disconnect-ai");
  await app.press("demo.leo");
  await app.waitFor("id:disconnect-ai");
  await app.window("main").pressClose();
  await app.waitUntil(() => app.window("main").state() === null);
  const restarted = await openMac(app.storage());
  await restarted.waitFor("id:disconnect-ai");
  await restarted.press("id:disconnect-ai");
  await restarted.waitUntil(() => !restarted.storage()[key]);
  await restarted.press("id:btn-new");
  expect(restarted.texts()).not.toContain("Disconnect AI");
  const off = await openMac(restarted.storage());
  await off.type("id:minibuffer-input", "show-ai-setup\n");
  await off.waitFor("text:Enable & Copy Prompt");
  expect(off.texts()).not.toContain("Disconnect AI");
});

test("AI setup can copy offline creation instructions without enabling access", async () => {
  const app = await openMac();
  await app.type("id:minibuffer-input", "show-ai-setup\n");
  await app.press("id:ai-copy-offline");
  await app.waitUntil(() => !!app.clipboard());
  const text = app.clipboard()!;
  expect(text).toContain("ai-read.md");
  expect(text).toContain("create");
  expect(text).not.toContain("context");
  expect(app.texts()).toContain(text);
  expect(app.texts()).not.toContain("Disconnect AI");
  expect(app.storage()["leonsh:ai-auto-connect"]).toBeUndefined();
  await app.press("id:ai-copy-prompt");
  await app.waitUntil(() => !!app.clipboard()?.includes("context"));
  await app.waitFor("id:disconnect-ai");
  await app.press("id:ai-toggle-access");
});

test("AI automatic access waits for an open outline when the last tab closes", async () => {
  const app = await openMac({ "leonsh:ai-auto-connect": "1" });
  await app.waitFor("id:disconnect-ai");
  await app.keyboard.press("mod+w");
  await app.waitUntil(() => !app.texts().includes("demo.leo"));
  await app.type("id:minibuffer-input", "show-ai-setup\n");
  await app.waitFor("text:Waiting for an outline");
  await app.window("ai-setup").pressClose();
  await app.press("id:btn-new");
  await app.type("id:minibuffer-input", "show-ai-setup\n");
  await app.waitFor("text:On");
  await app.press("id:ai-toggle-access");
});

test("AI setup can be dismissed or enabled without overwriting the clipboard", async () => {
  const app = await open("./TestApp.tsx", { platform: "macos", clipboard: "keep me" });
  await app.type("id:minibuffer-input", "show-ai-setup\n");
  await app.waitFor("id:ai-toggle-access");
  await app.window("ai-setup").pressClose();
  expect(app.texts()).not.toContain("Disconnect AI");
  await app.type("id:minibuffer-input", "show-ai-setup\n");
  await app.press("id:ai-toggle-access");
  await app.waitFor("id:disconnect-ai");
  expect(app.clipboard()).toBe("keep me");
  await app.press("id:ai-toggle-access");
  await app.waitFor("text:Enable & Copy Prompt");
  expect(app.texts()).not.toContain("Disconnect AI");
});

test("AI temporary sharing is opt-in and stops on request or switching outlines", async () => {
  const app = await openDesktop();
  expect(app.texts()).not.toContain("Disconnect AI");
  await app.type("id:minibuffer-input", "connect-ai\n");
  await app.press("id:disconnect-ai");
  expect(app.texts()).not.toContain("Disconnect AI");
  await app.type("id:minibuffer-input", "connect-ai\n");
  await app.waitFor("id:disconnect-ai");
  await app.press("id:btn-new");
  expect(app.texts()).not.toContain("Disconnect AI");
  await app.press("demo.leo");
  expect(app.texts()).not.toContain("Disconnect AI");
});

test("Windows: typing immediately replaces the inserted headline once", async () => {
  const app = await open("./TestApp.tsx", { platform: "windows", width: 1200, height: 800 });
  await app.keyboard.press("ctrl+i");
  // Send keys to the current focus without clicking or re-focusing the input.
  await app.keyboard.press("a");
  await app.keyboard.press("b");
  await app.keyboard.press("enter");
  expect(app.texts()).toContain("ab");

  await app.rightClick("label:ab");
  await app.chooseMenuItem("Insert Child");
  await app.paste("id:inline-headline-input", { text: "子节点" });
  await app.keyboard.press("enter");
  expect(app.texts()).toContain("子节点");
});

test("inserts node with inline rename, undoes and redoes", async () => {
  const app = await openDesktop();

  await app.press("id:btn-insert");
  await app.type("id:inline-headline-input", "Custom Title\n");
  expect(app.texts()).toContain("Custom Title");

  await app.press("id:btn-undo");
  expect(app.texts()).not.toContain("Custom Title");

  await app.press("id:btn-redo");
  expect(app.texts()).toContain("Custom Title");
});

test("clone icons mark both occurrences before the headline but not their shared children", async () => {
  const app = await openDesktop();
  await app.press("id:btn-new");
  await app.type("id:minibuffer-input", "insert-child Child row\n");
  await app.type("id:minibuffer-input", "contract-or-go-left\n");
  const markers = "id:outline-clone";
  expect(app.count(markers)).toBe(0);
  await app.press("id:btn-clone");
  expect(app.count("id:outline-tree >> text:Child row")).toBe(1);
  await app.press("label:New Outline >> nth=1", { position: { x: 4, y: 8 } });
  expect(app.count("id:outline-tree >> text:Child row")).toBe(2);
  expect(app.count(markers)).toBe(2);
  expect(app.count("id:outline-body")).toBe(0);
  for (const i of [0, 1]) {
    const marker = app.layout(`${markers} >> nth=${i}`)!;
    const title = app.layout(`text:New Outline >> nth=${i}`)!;
    expect(marker.x + marker.width <= title.x).toBe(true);
    expect(marker.y < title.y + title.height && marker.y + marker.height > title.y).toBe(true);
  }

  await app.press("id:btn-delete");
  expect(app.count(markers)).toBe(0);
  await app.press("id:btn-undo");
  expect(app.count(markers)).toBe(2);
  await app.press("id:btn-redo");
  expect(app.count(markers)).toBe(0);
});

test("clone disclosures open and close independently", async () => {
  const app = await openDesktop();
  await app.press("id:btn-new");
  await app.type("id:minibuffer-input", "insert-child abc\n");
  await app.type("id:minibuffer-input", "contract-or-go-left\n");
  await app.press("id:btn-clone");
  const toggle = (index: number) =>
    app.press(`label:New Outline >> nth=${index}`, { position: { x: 4, y: 8 } });
  const second = () => app.layout("label:New Outline >> nth=1")!;
  expect(app.count("id:outline-tree >> text:abc")).toBe(1);
  expect(app.layout("id:outline-tree >> text:abc")!.y < second().y).toBe(true);
  await toggle(1);
  expect(app.count("id:outline-tree >> text:abc")).toBe(2);
  await toggle(0);
  expect(app.count("id:outline-tree >> text:abc")).toBe(1);
  expect(app.layout("id:outline-tree >> text:abc")!.y > second().y).toBe(true);
  await toggle(1);
  expect(app.count("id:outline-tree >> text:abc")).toBe(0);
  await toggle(0);
  expect(app.count("id:outline-tree >> text:abc")).toBe(1);
  expect(app.layout("id:outline-tree >> text:abc")!.y < second().y).toBe(true);
});

test("clone and body indicators fit together on both marked nodes", async () => {
  const app = await openDesktop();
  await app.press("id:btn-new");
  await app.type("id:body-editor", "Shared text");
  await app.press("id:btn-mark");
  await app.press("id:btn-clone");
  expect(app.count("id:outline-clone")).toBe(2);
  expect(app.count("id:outline-body")).toBe(2);
  for (const i of [0, 1]) {
    const clone = app.layout(`id:outline-clone >> nth=${i}`)!;
    const body = app.layout(`id:outline-body >> nth=${i}`)!;
    expect(clone.width > 0 && body.width > 0 && clone.x + clone.width <= body.x).toBe(true);
  }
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

  await app.type("id:minibuffer-input", "open tests/fixtures/LeoPyRef.leo\n");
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

test("minibuffer shows the effective source of a bundled script and its local override", async () => {
  const app = await openDesktop();
  await app.type("id:minibuffer-input", "new-outline\n");
  await app.type("id:minibuffer-input", "to_");
  await app.waitFor("text:@command · Built-in");
  await app.keyboard.press("escape");
  await app.keyboard.press("f2");
  await app.type("id:inline-headline-input", "@settings\n");
  await app.type("id:minibuffer-input", "insert-child @command to_md\n");
  await app.type("id:body-editor", "g.es('custom export')");
  await app.type("id:minibuffer-input", "to_");
  await app.waitFor("text:@command · This outline / @settings");
  expect(app.texts()).not.toContain("@command · Built-in");
  await app.keyboard.press("tab");
  await app.keyboard.press("enter");
  await app.waitFor("text:custom export");
});

test("minibuffer passes literal arguments to a named script", async () => {
  const app = await openDesktop();
  await app.press("id:btn-insert");
  await app.type("id:inline-headline-input", "@command greet\n");
  await app.type("id:body-editor", 'g.es(script_args[0], args[1] + 1)');
  await app.type("id:minibuffer-input", 'greet("hello, world", 4)\n');
  await app.waitFor("text:hello, world 5");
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
  expect(app.count("id:outline-tree >> text:Welcome to Leo NSH")).toBe(0);

  await app.type("id:minibuffer-input", "chapter-select main\n");
  expect(app.texts()).toContain("Welcome to Leo NSH");
});

test("preview opens beside the editor independently of the lower tabs and gives the space back", async () => {
  const app = await openDesktop();
  const fullWidth = app.layout("id:body-editor")!.width;
  const body = app.value("id:body-editor");
  expect(app.count("id:preview-pane")).toBe(0);
  await app.press("id:tab-nav");
  await app.press("id:btn-preview");
  const editor = app.layout("id:body-editor")!;
  const preview = app.layout("id:preview-pane")!;
  expect(preview.x >= editor.x + editor.width - 1).toBe(true);
  expect(preview.width > 0 && editor.width < fullWidth).toBe(true);
  await app.drag("label:Resize editor and preview", { x: -60 });
  expect(app.layout("id:preview-pane")!.width > preview.width).toBe(true);
  expect(app.count("id:nav-input")).toBe(1);
  expect(app.texts()).toContain("Rendered");
  expect(app.texts()).toContain("Composed Code");
  expect(app.texts()).toContain("Leo NSH — Native Rust + NSH Rewrite of Leo Editor");

  await app.press("id:tab-find");
  await app.press("id:btn-preview-composed");
  expect(app.value("id:preview-code")).toMatch("# Leo NSH — Native Rust + NSH Rewrite of Leo Editor");
  await app.press("id:btn-close-preview");
  expect(app.count("id:preview-pane")).toBe(0);
  expect(app.layout("id:body-editor")!.width).toBe(fullWidth);
  expect(app.value("id:body-editor")).toBe(body);
  expect(app.count("id:outline-find-input")).toBe(1);
});

test("preview follows edits, toggling and changes of outline", async () => {
  const app = await openDesktop();
  await app.press("id:btn-new");
  await app.press("id:btn-preview");
  await app.type("id:body-editor", "# Live");
  expect(app.texts()).toContain("Live");
  await app.type("id:body-editor", " heading");
  expect(app.texts()).toContain("Live heading");
  await app.press("id:btn-preview");
  expect(app.count("id:preview-pane")).toBe(0);
  expect(app.value("id:body-editor")).toBe("# Live heading");
  await app.press("id:btn-preview");
  expect(app.texts()).toContain("Live heading");
  await app.press("demo.leo");
  expect(app.texts()).not.toContain("Live heading");
  expect(app.texts()).toContain("Leo NSH — Native Rust + NSH Rewrite of Leo Editor");
});

test("preview renders Markdown table cells, including Leo's syntax without outer pipes", async () => {
  const app = await openDesktop();
  await app.press("id:btn-new");
  await app.press("id:btn-preview");
  const table = "| 名称 | 数量 |\n| :--- | ---: |\n| 苹果 | 12 |";
  const body = "@language md\n" + table + "\n\nFirst Header | Second Header\n--- | ---\nA\\|B | **Bold**";
  await app.paste("id:body-editor", { text: body });
  expect(app.texts()).toContain("苹果");
  expect(app.texts()).toContain("A|B");
  expect(app.texts()).toContain("Bold");
  const header = app.layout("text:名称")!;
  const next = app.layout("text:数量")!;
  const cell = app.layout("text:苹果")!;
  expect(next.x > header.x && cell.y > header.y && cell.x === header.x).toBe(true);
  await app.press("id:btn-preview-composed");
  expect(app.value("id:preview-code")?.includes(table)).toBe(true);
  expect(app.value("id:body-editor")).toBe(body);
});

test("preview keeps fenced table examples literal and updates a live table", async () => {
  const app = await openDesktop();
  await app.press("id:btn-new");
  await app.press("id:btn-preview");
  const example = "Fruit | Count\n--- | ---\nPear | 4";
  await app.paste("id:body-editor", { text: "```md\n" + example + "\n```\n\nName | Qty\n--- | ---\nPlum | 5" });
  expect(app.texts()).not.toContain("Pear");
  expect(app.texts()).toContain("Plum");
  await app.type("id:body-editor", "6");
  expect(app.texts()).toContain("56");
});

test("outline reveals an external selection without waiting for an animation frame", async () => {
  const app = await open("./TestApp.tsx", { platform: "windows", width: 1200, height: 800, clock: {} });
  const command = (name: string) => app.type("id:minibuffer-input", name + "\n");
  await command("open-md-examples");
  await command("expand-all-subheads");
  const first = "id:outline-tree >> text:Markdown 与图表示例";
  const last = "id:outline-tree >> text:试试实时定位";
  expect(app.layout(first)?.clipped).toBe(false);
  expect(app.layout(last)?.clipped).not.toBe(false);

  // A browser click can arrive while the editor is not producing frames.
  app.clock!.pause();
  await command("goto-last-node");
  expect(app.texts()).toContain("/Markdown 与图表示例/试试实时定位");
  expect(app.layout(last)?.clipped).toBe(false);
  await command("goto-first-node");
  expect(app.layout(first)?.clipped).toBe(false);
});

test("browser preview: Markdown Examples opens an editable help tab and reuses it", async () => {
  const app = await openMac();
  const examples = () => app.type("id:minibuffer-input", "open-md-examples\n");
  await examples();
  expect(app.texts()).toContain("md-ex.leo");
  expect(app.texts()).toContain("第一期 · Markdown 排版");
  expect(app.texts()).toContain("第二期 · 专业图表");
  expect(app.openedUrls()).toEqual([]);
  await app.rightClick("label:Markdown 与图表示例");
  await app.chooseMenuItem("Preview Subtree in Browser");
  expect(app.openedUrls().length).toBe(1);
  await app.press("label:表格与对齐");
  await app.type("id:body-editor", "Edited sample");
  await app.press("demo.leo");
  await examples();
  expect(app.texts().some(t => t.includes("Edited sample"))).toBe(true);
  expect(app.openedUrls().length).toBe(1);
});

test("browser preview: right-click a Markdown root, keep it pinned and stop from another outline", async () => {
  const app = await openMac();
  await app.press("id:btn-new");
  await app.type("id:body-editor", "@language md\nIntro");
  await app.type("id:minibuffer-input", "insert-child Chapter\n");
  await app.rightClick("label:New Outline");
  await app.chooseMenuItem("Preview Subtree in Browser");
  const url = app.openedUrls()[0];
  expect(/^http:\/\/127\.0\.0\.1:\d+\/[0-9a-f]{32}\/$/.test(url)).toBe(true);
  await app.press("label:Chapter");
  await app.type("id:body-editor", "unsaved");
  await app.press("id:btn-new");
  await app.rightClick("label:New Outline");
  expect(app.menu()?.some(item => item.label === "Preview Subtree in Browser")).toBe(false);
  await app.chooseMenuItem("Stop Browser Preview");
  expect(app.count("id:stop-browser-preview")).toBe(0);
  expect(app.openedUrls()).toEqual([url]);
});

test("browser preview: any node has a mind map and switching views replaces the preview", async () => {
  const app = await openMac();
  await app.press("id:btn-new");
  await app.rightClick("label:New Outline");
  await app.chooseMenuItem("Preview Subtree as Mind Map");
  expect(app.count("id:stop-browser-preview")).toBe(1);
  const url = app.openedUrls()[0];
  expect(url.startsWith("http://127.0.0.1:")).toBe(true);
  await app.type("id:body-editor", "@language md\n");
  await app.rightClick("label:New Outline");
  await app.chooseMenuItem("Preview Subtree in Browser");
  expect(app.openedUrls().length).toBe(2);
  expect(app.openedUrls()[1] === url).toBe(false);
  await app.press("id:stop-browser-preview");
  expect(app.count("id:stop-browser-preview")).toBe(0);
});

test("browser preview: inherited Markdown, status bar stop and root deletion", async () => {
  const app = await openMac();
  await app.press("id:btn-new");
  await app.type("id:body-editor", "@language markdown\n");
  await app.type("id:minibuffer-input", "insert-child Topic\n");
  await app.rightClick("label:Topic");
  await app.chooseMenuItem("Preview Subtree in Browser");
  await app.press("id:stop-browser-preview");
  expect(app.count("id:stop-browser-preview")).toBe(0);
  await app.rightClick("label:Topic");
  await app.chooseMenuItem("Preview Subtree in Browser");
  expect(app.openedUrls().length).toBe(2);
  expect(app.openedUrls()[0] === app.openedUrls()[1]).toBe(false);
  await app.press("id:btn-delete");
  expect(app.count("id:stop-browser-preview")).toBe(0);
});

test("preview controls remain reachable at the minimum window size", async () => {
  const app = await openDesktop();
  await app.setViewport(760, 500);
  await app.press("id:btn-preview");
  await app.press("id:btn-preview-composed");
  await app.press("id:btn-preview-rendered");
  await app.press("id:btn-close-preview");
  expect(app.count("id:preview-pane")).toBe(0);
});

const SETTINGS_KEY = "leonsh:settings";

function storedSettings(app: Awaited<ReturnType<typeof open>>) {
  return JSON.parse(app.storage()["test:settings"] ?? "{}") as {
    values?: Record<string, unknown>;
    shortcuts?: Record<string, string[]>;
    themeOverrides?: { light: Record<string, string>; dark: Record<string, string> };
    customThemes?: { id: string; name: string; light: Record<string, string>; dark: Record<string, string> }[];
  };
}

/** As a desktop app, so that the settings window is a window of its own. */
async function openMac(storage?: Record<string, string>) {
  const app = await open("./TestApp.tsx", { platform: "macos", width: 1200, height: 800, storage });
  return app;
}

test("word wrap reflows long Chinese text without editing it or moving the caret", async () => {
  const app = await open("./TestApp.tsx", { platform: "windows", width: 1000, height: 680 });
  await app.type("id:minibuffer-input", "new-outline\n");
  const text = "正文测试" + "长行测试".repeat(59);
  const rows = () => app.texts().filter((t) => t.includes("长行")).length;
  await app.paste("id:body-editor", { text });
  expect(rows()).toBe(1);
  await app.keyboard.press("alt+z");
  await app.waitUntil(() => rows() > 1);
  expect(app.texts()).toContain("Ln 1, Col 241");
  expect(app.value("id:body-editor")).toBe(text);
  expect(storedSettings(app).values?.body_pane_wraps).toBe(true);
  const wideRows = rows();
  await app.setViewport(780, 680);
  await app.waitUntil(() => rows() > wideRows);
  await app.rightClick("text:" + app.texts().find((t) => t.startsWith("正文测试"))!);
  await app.chooseMenuItem("Word Wrap");
  await app.waitUntil(() => rows() === 1);
  expect(app.value("id:body-editor")).toBe(text);
  await app.press("id:btn-settings");
  await app.type("id:settings-search", "自动折行");
  await app.press("id:set-body_pane_wraps");
  await app.window("settings").pressClose();
  await app.waitUntil(() => rows() > 1);
  expect(app.value("id:body-editor")).toBe(text);
});

test("a node's wrap directive takes precedence over the personal setting", async () => {
  const app = await openMac();
  await app.type("id:minibuffer-input", "new-outline\n");
  const text = "@wrap\n" + "longword".repeat(50);
  await app.paste("id:body-editor", { text });
  await app.waitUntil(() => app.texts().filter((t) => t.includes("longword")).length > 1);
  await app.keyboard.press("alt+z");
  expect(storedSettings(app).values ?? {}).toEqual({});
  await app.press("id:btn-settings");
  await app.press("id:settings-page-editor");
  await app.waitFor("id:wrap-source");
  expect(app.texts()).toContain("The current node follows @wrap.");
  await app.window("settings").pressClose();
  expect(app.value("id:body-editor")).toBe(text);
});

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
  expect(app.storage()[SETTINGS_KEY]).toBeUndefined();
  // The core took the tab width: the status bar says tabs, and so would a new outline.
  await app.waitFor("Tabs: 2");

  await app.press("id:btn-settings");
  await app.press("id:settings-page-editor");
  expect(app.value("id:set-editor_font_size")).toBe("16");
  await app.press("id:reset-editor_font_size");
  expect(app.value("id:set-editor_font_size")).toBe("13");
  expect(JSON.parse(app.storage()["test:settings-edits"])).toEqual([
    { name: "editor_font_size", kind: "int", value: "13" },
  ]);
  // Names read as Leo reads them; what is no setting is dropped.
  expect(storedSettings(app).values).toEqual({ theme: "nord", color_scheme: "dark", tab_width: 2, outline_row_height: 36 });
});

test("settings: the GNX format defaults to UUID v4 and persists Leo's gnx-kind", async () => {
  const app = await openMac();
  await app.press("id:btn-settings");
  await app.press("id:settings-page-files");
  await app.waitFor("text:UUID v4");
  await app.press("id:set-gnx-kind");
  await app.press("text:Leo ID + timestamp");
  await app.waitUntil(() => storedSettings(app).values?.["gnx-kind"] === "none");
  expect(JSON.parse(app.storage()["test:settings-edits"])).toEqual([
    { name: "gnx-kind", kind: "string", value: "none" },
  ]);
  await app.press("id:reset-gnx-kind");
  await app.waitFor("text:UUID v4");
  expect(JSON.parse(app.storage()["test:settings-edits"])).toEqual([
    { name: "gnx-kind", kind: "string", value: "uuid" },
  ]);
});

test("settings: what an earlier build kept in Leo Editor's settings file is taken over once", async () => {
  // As the core hands it over: names as Leo compares them, values as written in the headlines.
  const earlier = {
    path: "/home/me/.leo/myLeoSettings.leo",
    scripts: 0,
    values: { theme: "nord", colorscheme: "dark", accentcolor: "#d97706", tabwidth: "2", editorfontsize: "99", nosuchsetting: "1" },
    shortcuts: { save: ["mod+s", "mod+e"] },
    themeOverrides: null,
    customThemes: null,
  };
  const app = await openMac({ "test:earlier-settings": JSON.stringify(earlier) });
  await app.waitUntil(() => app.storage()["test:earlier-taken"] !== undefined);
  // Five settings and one shortcut; the font size is cut to what the app allows.
  expect(app.storage()["test:earlier-taken"]).toBe("6");
  expect(storedSettings(app).values).toEqual({ theme: "nord", color_scheme: "dark", accent_color: "#d97706", tab_width: 2, editor_font_size: 40 });
  expect(storedSettings(app).shortcuts).toEqual({ save: ["mod+s", "mod+e"] });
  await app.waitUntil(() => app.viewStyle("id:workbench")?.backgroundColor === "#2e3440ff");
  await app.waitFor("Tabs: 2");
});

test("settings: Leo Editor's own settings file is not taken for LeoNSH's", async () => {
  // Only names Leo Editor has too: no build of LeoNSH wrote this file.
  const leo = { path: "/home/me/.leo/myLeoSettings.leo", scripts: 2, values: { tabwidth: "8", bodypanewraps: "True", targetlanguage: "python", gnxkind: "none" } };
  const app = await openMac({ "test:earlier-settings": JSON.stringify(leo) });
  await app.waitUntil(() => app.storage()["test:earlier-taken"] !== undefined);
  expect(app.storage()["test:earlier-taken"]).toBe("0");
  expect(app.storage()["test:settings"]).toBeUndefined();
  expect(app.texts()).not.toContain("Tabs: 8");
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

test("settings: themes of any name are kept apart, and one side is the whole theme", async () => {
  const app = await openMac();
  await app.press("id:btn-settings");

  // Two names that leave nothing to make an id of are still two themes.
  await app.type("id:theme-text", ":root{--background:#fdf6e3}");
  await app.type("id:theme-name", "护眼");
  await app.press("id:theme-add");
  await app.waitUntil(() => storedSettings(app).customThemes?.length === 1);
  await app.clear("id:theme-text");
  await app.type("id:theme-text", ".dark{--background:#101010}");
  await app.clear("id:theme-name");
  await app.type("id:theme-name", "暖白");
  await app.press("id:theme-add");
  await app.waitUntil(() => storedSettings(app).customThemes?.length === 2);
  const themes = storedSettings(app).customThemes ?? [];
  expect(themes.map((t) => [t.id, t.name])).toEqual([
    ["custom-theme", "护眼"],
    ["custom-theme-2", "暖白"],
  ]);
  // A theme with one side shows it in both appearances.
  expect(themes[0].dark).toEqual({ background: "#fdf6e3" });
  expect(themes[1].light).toEqual({ background: "#101010" });
  await app.press("id:theme-custom-theme");
  await app.press("id:scheme-dark");
  await app.waitUntil(() => app.viewStyle("id:workbench")?.backgroundColor === "#fdf6e3ff");
  // Added again under its name, a theme replaces itself.
  await app.clear("id:theme-text");
  await app.type("id:theme-text", ":root{--background:#eeeeee}");
  await app.clear("id:theme-name");
  await app.type("id:theme-name", "护眼");
  await app.press("id:theme-add");
  await app.waitUntil(() => app.viewStyle("id:workbench")?.backgroundColor === "#eeeeeeff");
  expect(storedSettings(app).customThemes?.map((t) => t.id)).toEqual(["custom-theme-2", "custom-theme"]);
}, 90_000); // In a real window the typing takes its time.

test("settings: an emptied field stays empty, and what was typed is taken when the window closes", async () => {
  const app = await openMac();
  await app.press("id:btn-settings");
  // The accent field can be emptied, and left empty it takes the accent away.
  await app.press("id:accent-blue");
  expect(storedSettings(app).values?.accent_color).toBe("#2563eb");
  await app.clear("id:accent-hex");
  await app.type("id:accent-hex", "#1");
  await app.clear("id:accent-hex");
  expect(app.value("id:accent-hex")).toBe("");
  await app.press("id:settings-page-editor");
  await app.waitUntil(() => storedSettings(app).values?.accent_color === undefined);

  // What was typed into a field is taken when the window closes, Return or not.
  await app.type("id:set-editor_font_family", "Menlo");
  await app.window("settings").pressClose();
  await app.waitUntil(() => storedSettings(app).values?.editor_font_family === "Menlo");

  // Same for per-token theme color rows on the Appearance page, and switching light/dark commits
  // to the appearance where the color was typed rather than the new one.
  await app.press("id:btn-settings");
  await app.press("id:settings-page-appearance");
  await app.press("id:scheme-light");
  await app.type("id:color-background", "#fafafa");
  await app.press("id:scheme-dark");
  await app.waitUntil(() => storedSettings(app).themeOverrides?.light?.background === "#fafafa");
  expect(storedSettings(app).themeOverrides?.dark?.background).toBeUndefined();

  // The appearance can also change while the field still has the keys (the system goes dark):
  // the field is not left, nothing takes what was typed, and when the window closes it still
  // belongs to the appearance it was typed in. (A press leaves the field first, so the press
  // above takes the color before the appearance changes.)
  await app.press("id:scheme-system");
  await app.setColorScheme("light");
  await app.type("id:color-foreground", "#111111");
  await app.setColorScheme("dark");
  await app.window("settings").pressClose();
  await app.waitUntil(() => storedSettings(app).themeOverrides?.light?.foreground === "#111111");
  expect(storedSettings(app).themeOverrides?.dark?.foreground).toBeUndefined();
});

test("settings: JSON that is not settings is refused, and keys the system keeps are named", async () => {
  const app = await openMac({ [SETTINGS_KEY]: JSON.stringify({ version: 1, values: { editor_font_size: 16 } }) });
  await app.press("id:btn-settings");
  await app.press("id:settings-page-json");
  await app.clear("id:settings-json");
  await app.type("id:settings-json", '{"values":"abc"}');
  await app.press("id:json-apply");
  await app.waitFor('text:"values" is a JSON object.');
  expect(storedSettings(app).values).toEqual({ editor_font_size: 16 });
  await app.clear("id:settings-json");
  await app.type("id:settings-json", '{"values":{"tab_width":2},"shortcuts":{"showShortcuts":["f1","mod+m"]}}');
  await app.press("id:json-apply");
  await app.waitFor("text:Applied. Cannot be shortcuts, not bound: mod+m (showShortcuts)");
  expect(storedSettings(app).values).toEqual({ tab_width: 2 });
});

test("save: local hooks require consent and edits invalidate it", async () => {
  const app = await openMac();
  const path = `target/ui-test-hooks-${Date.now()}/hooks.leo`;
  await app.type("id:minibuffer-input", "new-outline\n");
  await app.keyboard.press("f2");
  await app.type("id:inline-headline-input", "@settings\n");
  await app.type("id:minibuffer-input", "insert-child\n");
  await app.keyboard.press("f2");
  await app.type("id:inline-headline-input", "@on-save2\n");
  await app.type("id:body-editor", "g.es('ran ' + hook.tag);");
  const choices = ["Skip Local Hooks", "Trust and Save", "Cancel"];
  app.onDialog((dialog) => (dialog.title?.includes("local save hooks") ? choices.shift() ?? null : null));
  await app.type("id:minibuffer-input", `save-as ${path}\n`);
  await app.waitFor("text:saved: hooks.leo");
  expect(app.texts()).not.toContain("ran save2");
  await app.type("id:minibuffer-input", "save\n");
  await app.waitFor("text:ran save2");
  await app.type("id:minibuffer-input", "save\n");
  await app.waitUntil(() => app.count("ran save2") === 2);
  expect(app.dialogs().length).toBe(2);
  await app.clear("id:body-editor");
  await app.type("id:body-editor", "g.es('changed hook');");
  await app.keyboard.press("mod+s");
  await app.waitUntil(() => app.dialogs().length === 3);
  expect(app.texts()).not.toContain("changed hook");
});

test("save: the consent prompt lists each script, where it is declared and whose it is", async () => {
  const app = await openMac();
  await app.type("id:minibuffer-input", "new-outline\n");
  await app.keyboard.press("f2");
  await app.type("id:inline-headline-input", "abook\n");
  await app.paste("id:body-editor", {
    text: '@language md\n@on-save1 g.es("inline " + p.h)\n@on-save2 @command to_md("./abook.md")\n@on-save2 @command mine(1)',
  });
  await app.type("id:minibuffer-input", "insert-node @settings\n");
  await app.type("id:minibuffer-input", "insert-child @command mine\n");
  await app.paste("id:body-editor", { text: "g.es('one')\n\ng.es('two')\ng.es('three')\ng.es('four')\ng.es('five')\ng.es('six')" });
  await app.type("id:minibuffer-input", "insert-node @on-save1 tidy\n");
  await app.paste("id:body-editor", { text: "@language python\ng.es('tidy')" });
  app.onDialog((dialog) => (dialog.title?.includes("local save hooks") ? "Cancel" : null));
  const file = "target/ui-test-hook-prompt-" + Date.now() + "/abook.leo";
  await app.type("id:minibuffer-input", "save-as " + file + "\n");
  await app.waitUntil(() => app.dialogs().length === 1);
  const message = app.dialogs()[0].message ?? "";
  const lines = message.slice(message.indexOf("4 scripts of this outline will run:")).split("\n");
  expect(lines.slice(0, 5)).toEqual([
    "4 scripts of this outline will run:",
    "1. Before saving, in @settings › @on-save1 tidy (Python)",
    "│ g.es('tidy')",
    "2. Before saving, in node “abook” (JavaScript)",
    '│ g.es("inline " + p.h)',
  ]);
  expect(lines[5]).toBe('3. After saving, in node “abook”: to_md("./abook.md"), built into LeoNSH');
  expect(lines[6].startsWith("→ writes ") && lines[6].endsWith("abook.md")).toBe(true);
  // The bundled script is LeoNSH's: only the outline's own code is listed, cut after four lines.
  expect(lines.slice(7)).toEqual([
    "4. After saving, in node “abook”: mine(1), this outline’s own @command (JavaScript)",
    "│ g.es('one')",
    "│ g.es('two')",
    "│ g.es('three')",
    "│ g.es('four')",
    "│ … 2 more lines",
  ]);
  expect(app.texts()).not.toContain("saved: abook.leo");
});

test("save: a Markdown body hook sees its own children while a child is selected", async () => {
  const app = await openMac();
  await app.type("id:minibuffer-input", "new-outline\n");
  await app.keyboard.press("f2");
  await app.type("id:inline-headline-input", "abook\n");
  await app.type("id:body-editor", "@language md\n@on-save1 g.es(p.h + ' children: ' + p.numberOfChildren())");
  await app.type("id:minibuffer-input", "insert-child c1\n");
  await app.type("id:minibuffer-input", "insert-node c2\n");
  app.onDialog((dialog) => dialog.title?.includes("local save hooks") ? "Trust and Save" : null);
  const file = "target/ui-test-body-hook-" + Date.now() + "/abook.leo";
  await app.type("id:minibuffer-input", "save-as " + file + "\n");
  await app.waitFor("text:abook children: 2");
  await app.type("id:minibuffer-input", "insert-node c3\n");
  await app.keyboard.press("mod+s");
  await app.waitFor("text:abook children: 3");
  expect(app.dialogs().length).toBe(1);
});

test("save: to_md expands sections and indents the whole referenced code block", async () => {
  const app = await openMac();
  const dir = "target/ui-test-to-md-" + Date.now();
  await app.type("id:minibuffer-input", "new-outline\n");
  await app.keyboard.press("f2");
  await app.type("id:inline-headline-input", "abook\n");
  await app.type("id:body-editor", '@language md\n@on-save1  @command to_md("./abook.md")\nIntro');
  await app.type("id:minibuffer-input", "insert-child c1\n");
  await app.paste("id:body-editor", { text: "head\n<< Topic >>\ntail\nBEGIN:\n\n    <<code>>\n\nEND" });
  await app.type("id:minibuffer-input", "insert-child << Topic >>\n");
  await app.type("id:body-editor", "Chapter one");
  await app.type("id:minibuffer-input", "insert-node <<code>>\n");
  await app.paste("id:body-editor", { text: "```c\nvoid main(){\n\n   return;\n}\n```" });
  await app.press("id:outline-tree >> text:c1");
  await app.type("id:minibuffer-input", "contract-all\n");
  await app.type("id:minibuffer-input", "insert-node c2\n");
  app.onDialog((dialog) => dialog.message?.includes("abook.md") ? "Trust and Save" : null);
  await app.type("id:minibuffer-input", "save-as " + dir + "/book.leo\n");
  await app.waitFor("text:saved: book.leo");
  await app.type("id:body-editor", "g.es(JSON.stringify(g.readFile('abook.md')));");
  await app.press("id:btn-run-script");
  // Four spaces on every nonempty line, plus the three already before return.
  const expected = '---\ntitle: "abook"\n---\n\nIntro\n# c1\nhead\nChapter one\ntail\nBEGIN:\n\n'
    + '    ```c\n    void main(){\n\n       return;\n    }\n    ```\n\nEND\n# c2\n';
  await app.waitFor("text:" + JSON.stringify(expected));
});

test("save: Overwrite writes the outline over a file that changed outside", async () => {
  const app = await openMac();
  const dir = `target/ui-test-overwrite-${Date.now()}`;
  await app.type("id:minibuffer-input", "new-outline\n");
  await app.keyboard.press("f2");
  await app.type("id:inline-headline-input", "@clean note.txt\n");
  await app.type("id:body-editor", "ours");
  await app.type("id:minibuffer-input", `save-as ${dir}/t.leo\n`);
  await app.waitFor("text:saved: t.leo");

  // Something else writes the file (a script's g.writeFile is not the outline writing it).
  await app.press("id:btn-insert");
  await app.type("id:inline-headline-input", "writer\n");
  await app.type("id:body-editor", "g.writeFile('note.txt', 'theirs, and longer\\n'); g.es('written outside');");
  await app.press("id:btn-run-script");
  await app.waitFor("text:written outside");

  app.onDialog((dialog) => ((dialog.title ?? "").includes("changed on disk") ? "Overwrite" : null));
  await app.keyboard.press("mod+s");
  await app.waitUntil(() => app.dialogs().length === 1);

  await app.press("id:btn-insert");
  await app.type("id:inline-headline-input", "reader\n");
  await app.type("id:body-editor", "g.es('file:' + g.readFile('note.txt').trim());");
  await app.press("id:btn-run-script");
  await app.waitFor("text:file:ours");
});

test("rename: a headline that is being typed is kept when something else is done", async () => {
  const app = await openDesktop();
  await app.press("id:btn-insert");
  await app.type("id:inline-headline-input", "First Title");
  // Another node is made while the first one's headline is still being typed.
  await app.keyboard.press("mod+i");
  await app.type("id:inline-headline-input", "Second Title");
  // And a command is run from the toolbar.
  await app.press("id:btn-clone");
  expect(app.texts()).toContain("First Title");
  expect(app.count("id:outline-tree >> text:Second Title")).toBe(2);
});

test("auto-save: after five seconds two dirty files save without switching tabs or losing text", async () => {
  const app = await openMac();
  const dir = "target/ui-autosave-" + Date.now();
  const command = (cmd: string) => app.type("id:minibuffer-input", cmd + "\n");
  await app.press("id:btn-new");
  await command("save-as " + dir + "/one.leo");
  await app.waitFor("text:saved: one.leo");
  const start = Date.now();
  await app.type("id:body-editor", "first draft");
  await app.press("id:btn-new");
  await command("save-as " + dir + "/two.leojs");
  await app.waitFor("text:saved: two.leojs");
  await app.type("id:body-editor", "second draft");
  expect(app.texts()).toContain("Modified");
  await app.waitUntil(() => !app.texts().includes("Modified"), { timeout: 9000 });
  expect(Date.now() - start >= 4800).toBe(true);
  expect(app.value("id:body-editor")).toBe("second draft");
  expect(app.count("text:saved: one.leo")).toBe(2);
  expect(app.count("text:saved: two.leojs")).toBe(2);
  expect(app.dialogs().length).toBe(0);
  const reopened = await openMac();
  await reopened.type("id:minibuffer-input", "open " + dir + "/one.leo\n");
  expect(reopened.value("id:body-editor")).toBe("first draft");
  await reopened.type("id:minibuffer-input", "open " + dir + "/two.leojs\n");
  expect(reopened.value("id:body-editor")).toBe("second draft");
}, 18000);

test("auto-save: closing the main window immediately saves background edits and the current headline", async () => {
  const app = await openMac();
  const dir = "target/ui-close-save-" + Date.now();
  const command = (cmd: string) => app.type("id:minibuffer-input", cmd + "\n");
  await app.press("id:btn-new");
  await command("save-as " + dir + "/one.leo");
  await app.type("id:body-editor", "in background");
  await app.press("id:btn-new");
  await command("save-as " + dir + "/two.leo");
  await app.keyboard.press("f2");
  await app.type("id:inline-headline-input", "Unsubmitted title");
  app.onDialog(() => "Cancel");
  await app.window("main").pressClose();
  await app.waitUntil(() => app.window("main").state() === null);
  expect(app.dialogs().length).toBe(0);
  const reopened = await openMac();
  await reopened.type("id:minibuffer-input", "open " + dir + "/one.leo\n");
  expect(reopened.value("id:body-editor")).toBe("in background");
  await reopened.type("id:minibuffer-input", "open " + dir + "/two.leo\n");
  expect(reopened.texts()).toContain("Unsubmitted title");
});

test("auto-save: closing a file tab saves immediately, but Cancel keeps conflicting edits open", async () => {
  const app = await openMac();
  const path = "target/ui-tab-save-" + Date.now() + "/mine.leo";
  await app.press("id:btn-new");
  await app.type("id:minibuffer-input", "save-as " + path + "\n");
  await app.type("id:body-editor", "in a file tab");
  await app.keyboard.press("mod+w");
  await app.waitUntil(() => !app.texts().includes("mine.leo"));
  expect(app.dialogs().length).toBe(0);
  await app.type("id:minibuffer-input", "open " + path + "\n");
  expect(app.value("id:body-editor")).toBe("in a file tab");
  const other = await openMac();
  await other.type("id:minibuffer-input", "open " + path + "\n");
  await other.type("id:body-editor", "from another window");
  await other.keyboard.press("mod+s");
  await other.waitFor("text:saved: mine.leo");
  await app.type("id:body-editor", "local changes");
  app.onDialog(() => "Cancel");
  await app.window("main").pressClose();
  await app.waitUntil(() => app.dialogs().length === 1);
  expect(app.window("main").state()).not.toBeNull();
  expect(app.value("id:body-editor")).toContain("local changes");
  expect(app.texts()).toContain("Modified");
  const check = await openMac();
  await check.type("id:minibuffer-input", "open " + path + "\n");
  expect(check.value("id:body-editor")).toContain("from another window");
});

test("close: untitled outlines are asked about before the window or the app goes", async () => {
  const app = await openMac();
  await app.press("id:btn-insert");
  await app.type("id:inline-headline-input", "Unsaved Work\n");
  const asked: string[] = [];
  let answer = "Cancel";
  app.onDialog((dialog) => {
    asked.push(dialog.title ?? "");
    return answer;
  });

  // The close button asks, and Cancel leaves the window and the work as they are.
  await app.window("main").pressClose();
  await app.waitUntil(() => asked.length === 1);
  expect(asked[0]).toContain("Save changes");
  expect(app.window("main").state()).not.toBeNull();
  expect(app.texts()).toContain("Unsaved Work");

  // Quit asks too (a headless run can ask to quit; a real window is quit by the system).
  const canAskToQuit = await app.quitRequest().then(
    () => true,
    () => false,
  );
  if (canAskToQuit) {
    await app.waitUntil(() => asked.length === 2);
    expect(app.quit()).toBe(false);
    answer = "Don't Save";
    await app.quitRequest();
    await app.waitUntil(() => app.quit());
  } else {
    answer = "Don't Save";
    await app.window("main").pressClose();
    await app.waitUntil(() => app.window("main").state() === null);
  }
});

test("close: an outline with nothing to save closes without a question", async () => {
  const app = await openMac();
  const asked: string[] = [];
  app.onDialog((dialog) => {
    asked.push(dialog.title ?? "");
    return "Cancel";
  });
  await app.window("main").pressClose();
  await app.waitUntil(() => app.window("main").state() === null);
  expect(asked).toEqual([]);
});

test("tabs: with many outlines open, the one that is shown has its tab in sight", async () => {
  const app = await openMac();
  const tab = (name: string) => app.layout(`text:${name} >> nth=0`);
  for (let i = 0; i < 20; i++) await app.press("id:btn-new");
  // Twenty-one tabs do not fit in 1200 points: the bar scrolled to the newest.
  await app.waitUntil(() => tab("untitled-20.leo")?.clipped === false);
  expect(tab("demo.leo")?.clipped).toBe(true);

  // Scrolled away by hand, and another outline chosen: its tab comes into sight.
  await app.scroll("text:untitled-20.leo >> nth=0", -5000);
  expect(tab("untitled-20.leo")?.clipped).toBe(true);
  await app.press("text:demo.leo >> nth=0");
  await app.press("id:btn-new");
  await app.waitUntil(() => tab("untitled-21.leo")?.clipped === false);
});

test("nav: a result goes to its node, also after the outline changed or another one is shown", async () => {
  const app = await openDesktop();
  await app.press("id:tab-nav");
  await app.type("id:nav-input", "greet\n");
  const rows = app.count("id:nav-row");
  expect(rows > 0).toBe(true);
  await app.press("id:nav-row >> nth=0");
  const body = app.value("id:body-editor");
  expect(body).toMatch("greet");

  // A node goes in at the top: every place the list has is one too high now.
  await app.type("id:minibuffer-input", "goto-first-node\n");
  await app.type("id:minibuffer-input", "insert-node\n");
  expect(app.value("id:body-editor")).toBe("");
  await app.press("id:nav-row >> nth=0");
  expect(app.value("id:body-editor")).toBe(body);

  // The node is deleted: the result says so, and no other node is selected in its place.
  await app.type("id:minibuffer-input", "delete-node\n");
  const after = app.value("id:body-editor");
  await app.press("id:nav-row >> nth=0");
  expect(app.texts().some((t) => t.includes("is no longer in the outline"))).toBe(true);
  expect(app.value("id:body-editor")).toBe(after);

  // Another outline has none of these results.
  await app.clear("id:nav-input");
  await app.type("id:nav-input", "Welcome\n");
  expect(app.count("id:nav-row") > 0).toBe(true);
  await app.press("id:btn-new");
  expect(app.count("id:nav-row")).toBe(0);
});

test("shortcuts: with Settings in front they leave the outline alone, and the close key closes Settings", async () => {
  const app = await openMac();
  await app.press("id:btn-settings");
  await app.waitUntil(() => app.window("settings").state()?.focused === true);
  // Once the window has drawn all it shows, what is on screen stays as it is.
  await app.wait(400);
  const before = app.texts();
  await app.keyboard.press("mod+i");
  await app.keyboard.press("mod+b");
  await app.wait(150);
  expect(app.count("id:inline-headline-input")).toBe(0);
  expect(app.texts()).toEqual(before);

  // The key that opens the shortcuts' list is not about the outline: it works from here, and
  // the key that closes an outline closes the window in front, and only that one.
  await app.keyboard.press("f1");
  await app.waitUntil(() => app.windowIds().includes("shortcuts"));
  await app.waitUntil(() => app.window("shortcuts").state()?.focused === true);
  await app.keyboard.press("mod+w");
  await app.waitUntil(() => !app.windowIds().includes("shortcuts"));
  expect(app.windowIds()).toEqual(["main", "settings"]);
  await app.window("settings").pressClose();

  await app.press("id:btn-settings");
  await app.waitUntil(() => app.window("settings").state()?.focused === true);
  await app.keyboard.press("mod+w");
  await app.waitUntil(() => !app.windowIds().includes("settings"));
  expect(app.windowIds()).toEqual(["main"]);
  expect(app.dialogs()).toEqual([]);

  // Back in the outline's window, the same keys are the outline's again.
  await app.keyboard.press("mod+i");
  await app.waitFor("id:inline-headline-input");
});

test("settings: every command's keys can be recorded, and a theme is read past comments and @import", async () => {
  const app = await openMac();
  await app.press("id:btn-settings");
  await app.press("id:settings-page-shortcuts");
  // Each command is listed once: one recorder opens for it.
  expect(app.count("id:record-focusFind")).toBe(1);
  await app.press("id:record-focusFind");
  await app.waitFor("id:shortcut-recorder");
  expect(app.count("id:shortcut-recorder")).toBe(1);
  await app.keyboard.press("mod+b");
  await app.waitUntil(() => storedSettings(app).shortcuts?.focusFind !== undefined);
  expect(storedSettings(app).shortcuts?.focusFind).toEqual(["mod+alt+f", "mod+b"]);
  expect(app.count("id:shortcut-recorder")).toBe(0);
  // A key whose command cannot run just now (Save, with nothing to save) is taken too.
  await app.press("id:record-focusFind");
  await app.waitFor("id:shortcut-recorder");
  await app.keyboard.press("mod+s");
  await app.waitUntil(() => storedSettings(app).shortcuts?.focusFind?.length === 3);
  expect(storedSettings(app).shortcuts?.focusFind).toEqual(["mod+alt+f", "mod+b", "mod+s"]);

  await app.press("id:settings-page-appearance");
  await app.type(
    "id:theme-text",
    '@import "tailwindcss";\n/* Light { not: a rule } */\n:root { --background: #112233; /* the page */ --foreground: #f0f0f0; }\n/* Dark */\n.dark { --background: #000000; }',
  );
  await app.type("id:theme-name", "Commented");
  await app.press("id:theme-add");
  await app.waitUntil(() => app.viewStyle("id:workbench")?.backgroundColor === "#112233ff");
  const theme = storedSettings(app).customThemes?.find((t) => t.id === "custom-commented");
  expect(theme?.light).toEqual({ background: "#112233", foreground: "#f0f0f0" });
  expect(theme?.dark).toEqual({ background: "#000000" });
});

test("body tabs: the 12 most recently visited editors survive across groups and reopening", async () => {
  const app = await openMac();
  await app.setViewport(1900, 820);
  const command = (cmd: string) => app.type("id:minibuffer-input", cmd + "\n");
  await app.press("id:btn-new");
  await command("insert-node N1");
  await app.type("id:body-editor", "keep these edits");
  for (let i = 2; i <= 11; i++) await command("insert-node N" + i);
  expect(app.count("id:body-tab-0")).toBe(12);
  await app.press("label:Edit node New Outline");
  await command("insert-node N12");
  expect(app.count("id:body-tab-0")).toBe(12);
  expect(app.count("label:Edit node N1")).toBe(0);
  expect(app.count("label:Edit node New Outline")).toBe(1);
  await app.press("id:outline-tree >> text:N1");
  expect(app.value("id:body-editor")).toBe("keep these edits");
  expect(app.count("label:Edit node N2")).toBe(0);
  await app.press("label:Edit node N3");
  await app.press("label:Edit node N1");
  await app.press("id:toggle-editor-split");
  await command("save-as target/ui-test-tabs-" + Date.now() + "/tabs.leo");
  await app.waitFor("text:saved: tabs.leo");
  const restored = await openMac(app.storage());
  await restored.waitFor("id:body-editor-right");
  await restored.type("id:minibuffer-input", "insert-node N13\n");
  expect(restored.count("id:body-tab-0") + restored.count("id:body-tab-1")).toBe(12);
  expect(restored.count("label:Edit node N3")).toBe(1);
  expect(restored.count("label:Edit node N4")).toBe(0);
}, 30000);

test("body tabs: split, edit both sides, switch outlines and merge", async () => {
  const app = await openDesktop();
  await app.press("id:btn-new");
  await app.type("id:body-editor", "left");
  await app.type("id:minibuffer-input", "insert-node Second\n");
  await app.type("id:body-editor", "right");
  expect(app.count("id:body-tab-0")).toBe(2);
  await app.press("label:Edit node New Outline");
  expect(app.value("id:body-editor")).toBe("left");
  await app.press("label:Edit node Second");
  await app.press("id:toggle-editor-split");
  expect(app.value("id:body-editor-right")).toBe("right");
  expect(app.value("id:body-editor")).toBe("left");
  const left = app.layout("id:body-editor")!;
  expect(left.x + left.width <= app.layout("id:body-editor-right")!.x).toBe(true);
  await app.type("id:body-editor", "1");
  expect(app.texts()).toContain("/New Outline");
  await app.type("id:body-editor-right", "2");
  expect(app.texts()).toContain("/Second");
  await app.press("demo.leo");
  expect(app.count("id:body-editor-right")).toBe(0);
  await app.press("untitled-1.leo");
  expect(app.value("id:body-editor")).toBe("left1");
  expect(app.value("id:body-editor-right")).toBe("right2");
  await app.press("id:toggle-editor-split");
  expect(app.count("id:body-editor-right")).toBe(0);
  expect(app.value("id:body-editor")).toBe("right2");
  await app.press("label:Close node tab Second");
  expect(app.value("id:body-editor")).toBe("left1");
  await app.press("label:Second");
  expect(app.value("id:body-editor")).toBe("right2");
});

test("body tabs: a single tab splits into synchronized views, then follows separate nodes", async () => {
  const app = await openDesktop();
  await app.press("id:btn-new");
  await app.press("id:toggle-editor-split");
  await app.type("id:body-editor-right", "shared");
  expect(app.value("id:body-editor")).toBe("shared");
  await app.type("id:minibuffer-input", "insert-child Topic\n");
  expect(app.count("id:body-tab-1")).toBe(1);
  await app.type("id:body-editor-right", "child");
  expect(app.value("id:body-editor")).toBe("shared");
  await app.press("id:btn-undo");
  expect(app.value("id:body-editor-right")).toBe("");
  await app.press("id:btn-redo");
  expect(app.value("id:body-editor-right")).toBe("child");
  await app.press("id:btn-delete");
  expect(app.count("id:body-editor-right")).toBe(0);
  expect(app.value("id:body-editor")).toBe("shared");
});

test("body tabs: moved nodes keep their edits, independent directives and saved bodies", async () => {
  const app = await openDesktop();
  const command = (cmd: string) => app.type("id:minibuffer-input", cmd + "\n");
  const path = "target/ui-test-editors-" + Date.now() + "/split.leo";
  await app.press("id:btn-new");
  await app.paste("id:body-editor", { text: "@tabwidth -2\nfirst" });
  await command("insert-node Other");
  await app.paste("id:body-editor", { text: "@tabwidth -8\nsecond" });
  await app.press("id:toggle-editor-split");
  await command("move-outline-up");
  await app.press("label:Edit node New Outline");
  expect(app.texts()).toContain("Spaces: 2");
  await app.type("id:body-editor", " A");
  await app.press("label:Edit node Other");
  expect(app.texts()).toContain("Spaces: 8");
  await app.type("id:body-editor-right", " B");
  await command("save-as " + path);
  await app.waitFor("text:saved: split.leo");
  await command("revert");
  await app.press("label:Edit node New Outline");
  expect(app.value("id:body-editor")).toBe("@tabwidth -2\nfirst A");
  await app.press("label:Edit node Other");
  expect(app.value("id:body-editor-right")).toBe("@tabwidth -8\nsecond B");
});

test("body tabs: move between groups and close others without deleting nodes", async () => {
  const app = await openMac();
  await app.press("id:btn-new");
  await app.type("id:minibuffer-input", "insert-node Middle\n");
  await app.type("id:minibuffer-input", "insert-node End\n");
  await app.rightClick("label:Edit node End");
  await app.chooseMenuItem("Split Right");
  await app.rightClick("label:Edit node Middle");
  await app.chooseMenuItem("Move to Right Group");
  expect(app.count("id:body-tab-1")).toBe(2);
  await app.rightClick("label:Edit node End");
  await app.chooseMenuItem("Close Other Tabs");
  expect(app.count("id:body-tab-1")).toBe(1);
  expect(app.count("id:outline-tree >> text:Middle")).toBe(1);
  await app.press("id:close-body-tab-1");
  expect(app.count("id:body-editor-right")).toBe(0);
  expect(app.texts()).toContain("/New Outline");
});

test("body tabs: drag to split right and below, then drag between groups", async () => {
  const app = await openMac();
  await app.press("id:btn-new");
  await app.type("id:body-editor", "original");
  await app.type("id:minibuffer-input", "insert-node Middle\n");
  await app.type("id:body-editor", "two");
  await app.type("id:minibuffer-input", "insert-node End\n");
  await app.type("id:body-editor", "three");
  async function drag(name: string, dest: string, x: number, y: number) {
    const src = "label:Edit node " + name;
    const a = app.layout(src)!;
    const b = app.layout(dest)!;
    await app.drag(src, { x: b.x + x * b.width - a.x - a.width / 2, y: b.y + y * b.height - a.y - a.height / 2 });
  }
  await drag("Middle", "id:body-editor", 0.9, 0.5);
  expect(app.value("id:body-editor-right")).toBe("two");
  await drag("New Outline", "id:body-editor", 0.5, 0.9);
  expect(app.value("id:body-editor-2")).toBe("two");
  expect(app.value("id:body-editor-right")).toBe("original");
  expect(app.layout("id:body-editor-right")!.y > app.layout("id:body-editor")!.y).toBe(true);
  await drag("End", "id:body-editor-2", 0.5, 0.5);
  expect(app.count("id:body-tab-1")).toBe(2);
  expect(app.value("id:body-editor-right")).toBe("three");
});

test("body tabs: float, edit and return to the main window", async () => {
  const app = await openMac();
  await app.press("id:btn-new");
  await app.type("id:minibuffer-input", "insert-node Notes\n");
  await app.rightClick("label:Edit node Notes");
  await app.chooseMenuItem("Float in New Window");
  await app.waitFor("id:floating-body");
  await app.type("id:floating-body", "in a window");
  await app.press("id:dock-editor");
  expect(app.count("id:floating-body")).toBe(0);
  expect(app.value("id:body-editor")).toBe("in a window");
});

test("body tabs: drag outside, save from floating editor and dock on window close", async () => {
  const app = await openMac();
  await app.press("id:btn-new");
  await app.type("id:minibuffer-input", "insert-node Notes\n");
  await app.type("id:minibuffer-input", "save-as target/float-save-" + Date.now() + "/window.leo\n");
  await app.waitFor("text:saved: window.leo");
  await app.drag("label:Edit node Notes", { x: -1200, y: 150 });
  await app.waitFor("id:floating-body");
  await app.type("id:floating-body", "dropped");
  await app.keyboard.press("mod+s");
  await app.waitUntil(() => !app.texts().includes("Modified"));
  const id = app.windowIds().find((k) => k.startsWith("node-"))!;
  await app.window(id).pressClose();
  await app.waitUntil(() => !app.windowIds().includes(id));
  await app.type("id:minibuffer-input", "revert\n");
  await app.press("label:Edit node Notes");
  expect(app.value("id:body-editor")).toBe("dropped");
});

test("editor layout: manual reopen and session startup restore nested groups per file", async () => {
  const app = await openMac();
  const dir = "target/ui-test-layout-" + Date.now();
  const path = dir + "/notes.leo";
  const command = (cmd: string) => app.type("id:minibuffer-input", cmd + "\n");
  await app.press("id:btn-new");
  await app.type("id:body-editor", "root content");
  await command("insert-node Side");
  await app.type("id:body-editor", "side content");
  await command("insert-node Below");
  await app.type("id:body-editor", "lower content");
  await command("save-as " + path);
  await app.waitFor("text:saved: notes.leo");
  await app.rightClick("label:Edit node Side");
  await app.chooseMenuItem("Split Right");
  await app.rightClick("label:Edit node Below");
  await app.chooseMenuItem("Split Down");
  await app.press("label:Edit node Side");
  expect(app.texts()).not.toContain("Modified");
  const saved = app.storage();
  const key = Object.keys(saved).find((k) => k.startsWith("leonsh:editor-layout:"))!;
  expect(saved[key]).not.toContain("root content");
  await app.keyboard.press("mod+w");
  expect(app.count("id:body-editor-2")).toBe(0);
  await command("open " + path);
  await app.waitFor("id:body-editor-2");
  expect(app.value("id:body-editor")).toBe("root content");
  expect(app.value("id:body-editor-right")).toBe("lower content");
  expect(app.value("id:body-editor-2")).toBe("side content");
  expect(app.texts()).toContain("/Side");

  const restarted = await openMac(saved);
  await restarted.waitFor("id:body-editor-2");
  expect(restarted.value("id:body-editor-2")).toBe("side content");
  expect(restarted.layout("id:body-editor-right")!.y > restarted.layout("id:body-editor")!.y).toBe(true);
  expect(restarted.texts()).toContain("/Side");
  await restarted.type("id:minibuffer-input", "save-as " + dir + "/copy/notes.leo\n");
  await restarted.waitFor("text:saved: notes.leo");
  await restarted.press("id:toggle-editor-split");
  await restarted.waitUntil(() => Object.keys(restarted.storage()).filter((k) => k.startsWith("leonsh:editor-layout:")).length === 2);
  const copy = await openMac(restarted.storage());
  await copy.waitFor("label:Edit node Side");
  expect(copy.count("id:body-editor-2")).toBe(0);
  expect(copy.count("id:body-tab-0")).toBe(3);
  await copy.type("id:minibuffer-input", "open " + path + "\n");
  await copy.waitFor("id:body-editor-2");
  expect(copy.value("id:body-editor-2")).toBe("side content");
});

test("editor layout: floating tabs return, removed nodes and damaged cache are safe", async () => {
  const app = await openMac();
  const path = "target/ui-test-layout-" + Date.now() + "/float.leo";
  await app.press("id:btn-new");
  await app.type("id:minibuffer-input", "insert-node Detached\n");
  await app.type("id:body-editor", "saved body");
  await app.type("id:minibuffer-input", "save-as " + path + "\n");
  await app.waitFor("text:saved: float.leo");
  await app.rightClick("label:Edit node Detached");
  await app.chooseMenuItem("Float in New Window");
  await app.waitFor("id:floating-body");
  const saved = app.storage();
  const key = Object.keys(saved).find((k) => k.startsWith("leonsh:editor-layout:"))!;
  // Simulate a move in a different editor while keeping the old local layout.
  await app.press("id:dock-editor");
  await app.type("id:minibuffer-input", "move-outline-up\n");
  await app.press("id:btn-save");
  await app.waitUntil(() => !app.texts().includes("Modified"));
  const restored = await openMac(saved);
  await restored.waitFor("id:floating-body");
  expect(restored.value("id:floating-body")).toBe("saved body");
  await restored.press("id:dock-editor");
  await restored.press("id:btn-delete");
  await restored.press("id:btn-save");
  await restored.waitFor("text:saved: float.leo");
  const changed = await openMac(saved);
  await changed.waitFor("text:float.leo");
  expect(changed.count("id:body-tab-0")).toBe(1);
  expect(changed.count("id:floating-body")).toBe(0);
  expect(changed.value("id:body-editor")).toBe("");
  const invalid = await openMac({ ...saved, [key]: "{" });
  await invalid.waitFor("text:float.leo");
  expect(invalid.count("id:body-tab-0")).toBe(1);
});
