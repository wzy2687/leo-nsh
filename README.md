# Leo NSH

Leo NSH takes its design from **[Leo Editor](https://github.com/leo-editor/leo-editor)**, created by Edward K. Ream and developed by the Leo community. This independent Rust implementation brings Leo’s outlines, cloned nodes, and literate programming workflow to a native desktop app.

Thank you to the **[NSH (Native Shell)](https://github.com/longbridge/nsh)** team for the native UI framework behind Leo NSH, including the outline tree, code editor, and desktop menus.

[命令与保存事件速查（中文）](docs/commands.md)

[工作区同步与合并（中文）](docs/sync.md) · [独立 Rust 同步服务](leo-nsh-sync/README.md)

## Workspace sync

Register each device with the [standalone Rust service](leo-nsh-sync/README.md). The service listens on loopback by default. For multiple machines, [configure Tailscale IPv4 with an explicit IP allowlist or use an HTTPS reverse proxy](leo-nsh-sync/README.md#跨机器连接). In **Settings → Sync**, choose a local folder, enter the server address and device token, then choose **Preview** and **Save & Enable**. Sync starts only after you opt in on that device. Use the **Sync** tab beside **Find** to check versions, sync manually, or compare conflicting edits.

By default, only standalone UTF-8 XML `.leo` files participate. To sync `.leojs`, Markdown, external sources and attachments, update the server and select **Include external files and attachments** before previewing. This includes supported files throughout the folder. Exclude private or generated paths before enabling. The [server limits](leo-nsh-sync/README.md#同步大小限制) default to 128 MiB per file and 512 MiB per linked group of up to 256 files. Updated clients and servers transfer only missing content-defined chunks, compress them with Zstd when smaller, and resume verified packets after a disconnect. Older servers use whole-file transfers. The client checks linked files together and waits for unsaved edits before refreshing an open outline. Remote updates do not run save hooks.

Choose **Sync → History** beside a file to compare versions, including deletions. **Restore as New Version** restores the linked files together and keeps the previous version available. Keep independent backups of the workspace and service database.

## AI assistants

Read the [Leo file guide for AI assistants](docs/ai-leo.md) or run `leonsh guide` offline. Both give the same instructions for creating outlines, identifying clones and editing the active document safely.

**Create an outline offline.** Run `leonsh create notes.leo` for a single starter node, or pipe a UTF-8 JSON tree into `leonsh create notes.leo --stdin`. A node takes a single-line `headline` and optional `body` and `children`. Use a JSON array for multiple roots. The CLI supports both `.leo` and `.leojs`, assigns UUID v4 identifiers and refuses to overwrite existing files. The editor can stay closed. Use **Help → Connect AI… → Copy Offline Prompt** to install the Skill without enabling access to open outlines.

```json
{"headline":"Notes","body":"@language md\n","children":[{"headline":"Chapter 1","body":"First draft"}]}
```

**Edit an open outline.**

Choose **Help → Connect AI… → Enable & Copy Prompt** once and paste the prompt into your local assistant. It points to [ai-read.md](ai-read.md) in this installation and asks the assistant to set up the bundled Skill and verify the CLI. Choose **Enable Only** if the Skill is already installed. After moving LeoNSH, copy the prompt again to update the path.

Automatic access is off by default. Enabling it lets local processes with access to the session credentials read and edit the active outline, including unsaved changes. LeoNSH remembers your choice locally and opens a fresh session when you switch outlines or restart. **Disconnect AI** in the status bar stops sharing and disables automatic access. For temporary access to just one outline, use `connect-ai` in the Minibuffer with automatic access off.

Each edit batch is one **Outline → Undo** step. Online commands work only on the active outline. Edits made with `apply` follow the same automatic save rules as typing. If you want to review a proposal before it reaches disk, ask the assistant to show a plan before calling `apply`.

## Architecture

- **Rust Core Engine (`ext/leonsh-native/`)**: Zero Python/PyQt dependencies, exposed to TSX via `#[native_module("leonsh-native")]`:
  - `src/model.rs`: DAG outline (`VNode`, index-path `Position`, live **Clones** with DAG cycle protection, Hoist/De-hoist, node marks, dirty tracking, `@language` inheritance)
  - `src/xml.rs`: `.leo` XML (`file_format="2"`) reader and writer. The writer's output is byte-for-byte what Leo writes: the tree of an `@file` node is kept in its external file, not in the `.leo` file
  - `src/undo.rs`: Unified Undo/Redo manager covering outline mutations and coalesced text edits. Undo steps share the nodes that did not change, so a step costs what changed, however large the outline
  - `src/find.rs`: Global headline/body search, clone-safe Replace All, and **Clone-Find** (`Found:` live-clone organizer)
  - `src/sentinels.rs`: Leo's external file format, ported from `leoAtFile.py`: the writer (`@others`, `<< section >>`, `@all`, doc parts, `@first`/`@last`, `@verbatim`, clones), the reader, and the `@clean` update algorithm (changed lines of a file without sentinels go back to the nodes they came from)
  - `src/atfile.rs`: External files of an outline (`@file`, `@clean`, `@nosent`, `@edit`, `@auto`): paths, reading, composing and writing
  - `src/langs.rs`: Leo's tables of languages, comment delimiters and file extensions
  - `src/script.rs`: The script engine (below)
- **Native UI (`App.tsx`, `src/types.ts`)**:
  - Resizable workspace with an Outline tree above Log, Nav, and Find on the left and a native editor with syntax highlighting, line numbers, and folding on the right.
  - Toggle **Preview** in the toolbar or **View → Preview** to open a live pane beside the editor. Drag the divider to resize it. Choose **Rendered** for Markdown or **Composed Code** to see expanded `@others` and section references.
  - Native Command Palette / Minibuffer (`Command` + `Dialog`, `Cmd/Ctrl+Shift+P`)
  - Native desktop application menu (`Menu.setApplicationMenu`) and keymap bindings
  - Scripts in JavaScript or TypeScript (`Cmd/Ctrl+B`), run by an engine inside the Rust core
  - Settings (`src/settings.ts`), themes (`src/themes.ts`) and the settings window (`src/views/SettingsWindow.tsx`); shortcuts the user can change (`src/shortcuts.ts`)

## Node tabs and side-by-side editing

Select a node in the outline to open its body in a tab. Selecting it again, including through a clone, reuses that tab. LeoNSH remembers the tab order, selected nodes, nested splits, pane sizes and floating editors locally for each saved file. Reopening the same path restores its layout, even when startup session restore is off. Save As starts a separate layout for the new path.

Each outline keeps up to 12 body tabs across all editor groups and floating windows. Opening a thirteenth closes the least recently visited tab, keeping at least one editor in the main window. Closing a tab leaves its node and edits in the outline. Visit order is restored with the layout.

Layout changes leave the outline file untouched. The cache stores node identifiers and positions, with no body text. LeoNSH follows moved nodes by GNX and skips missing nodes.

Drag a node tab to the left, right, top or bottom edge of an editor to split it. Repeat inside any group to nest splits. Drop in the center to join a group, or on its tab bar to choose the order. Drag a divider to resize. The split button and the tab's **Split Right** and **Split Down** menus also work with a single tab, showing a second view of the same node until you select another. **View → Merge Editor Groups** brings the docked tabs together.

On desktop, keep at least one tab in the main window. Drag another tab outside the window or right-click it and choose **Float in New Window**. Use **Return to Main Window** or close the floating window to put it back. Direct drag between windows is unavailable.

Click an editor to make its node current for the outline and Preview. Closing a node tab leaves its edits in the outline. Saving writes the changes from all groups and floating editors.

## Automatic saving

LeoNSH saves each modified outline to its existing path five seconds after the first unsaved edit, including AI edits. Continued typing and switching between files leave that deadline in place. Closing a file tab, closing the main window or quitting flushes pending changes immediately. New outlines and built-in examples need a destination. Use **Save As** or choose where to save when closing.

Automatic saves run trusted save hooks and update external files just like Save. If a file changed on disk, a hook needs approval or a write fails, the outline stays open for review. See **Log** and use **Save** to resolve the issue. A hook that edits the outline after saving also pauses automatic saves to prevent a loop.

## Live Markdown preview in a browser

Choose **Help → Markdown Examples (md-ex.leo)** or run `open-md-examples` in the Minibuffer to explore [the complete sample outline](docs/md-ex.leo). The built-in copy opens in an editable tab. Selecting the menu item again returns to the same tab with your edits intact. Use **Save As** to keep a copy. If you move it, adjust the image node's `@path` to point to the directory containing `app-icon.png`.

Right-click a Markdown node in the outline and choose **Preview Subtree in Browser**. Use `@language md` or `@language markdown` in the body or an ancestor, or select an `@auto-md` tree. The default browser opens a read-only page with a table of contents. The selected node is the document title. Its children start at heading level one, including those in collapsed branches. Section definitions such as `<< topic >>` expand at their references. The preview skips `@ignore` branches and renders each body as a separate Markdown block.

Select or edit a descendant to highlight it in the browser's table of contents and scroll it into view if needed. Changes to text, headings and tree order appear without saving. Switching tabs keeps the original root pinned. Selecting a node outside that tree leaves the page in place.

Turn on **反向同步** in the page header to select a node in LeoNSH by clicking its table of contents entry, heading or body. LeoNSH reveals the exact occurrence in the outline and opens its body. Clicking an expanded `<< topic >>` passage selects the chapter that contains it. Scrolling, selecting text and following Markdown links leave the editor in place. The switch starts off on each new page.

Starting a preview for another root or switching between the document and mind map replaces the previous preview. Choose **Stop Browser Preview** in the status bar or an outline node's context menu to disconnect. Closing the source file or removing the last occurrence of the root also stops the service.

Try [the sample outline](docs/markdown-preview.leo) in LeoNSH. Right-click its root to start the preview. The menu at the top right switches between GitHub, Solarized, dark and Chinese reading themes. The choice lasts for the current browser session on that preview URL.

The browser renders Markdown locally, including the following extensions.

- GitHub tables, task lists, strikethrough, alerts such as `> [!TIP]`, and footnotes scoped to each node
- Syntax highlighting for fenced code with a language name and diagrams in `mermaid` fences. Incomplete diagrams keep their source visible while you type.
- KaTeX math with `$x^2$` or `$$...$$`, Chinese emphasis, emoji shortcodes, `==highlight==`, `x^2^` and `H~2~O`
- Relative image links such as `![Map](images/route.png)`. Paths start in the saved outline's directory and follow inherited `@path` directives. Keep each image within the resulting directory or its subdirectories. PNG, JPEG, GIF, WebP, BMP and SVG files up to 24 MiB each are supported.

The service listens only on `127.0.0.1` at a temporary URL. Keep the URL private. The preview serves only explicitly referenced local images, displays raw HTML as text, and never runs node scripts or fetches remote images. These extensions apply to the browser preview. The native Preview pane retains its own renderer.

### Mind map with Markdown notes

Right-click **any** outline node and choose **Preview Subtree as Mind Map**. Each visible occurrence has its own place on the map, including clones and section definitions. The map skips `@ignore` branches. Click a node to read its Markdown body on the right, including local images, math and diagrams. Drag the canvas to pan, scroll to zoom, use **+** or **−** on a branch to expand or collapse it, and drag the divider to resize the two panes.

A standalone `<< topic >>` reference, even when indented, links to the first matching definition below the referring node. Click it to open the note and reveal the branch. Use the back arrow above the note to return. The document view still expands the same reference in place.

Selecting or editing a node in LeoNSH updates the map and its note without saving. By default, you can browse the map independently. Turn on **反向同步** in the page header to make LeoNSH follow clicks on map nodes, section links, breadcrumbs and the back arrow. LeoNSH switches to the source tab if needed, expands the path, scrolls the exact occurrence into view and shows its body. Panning, zooming and folding branches stay local to the browser. Each new page starts with the switch off.

Try **Help → Markdown Examples (md-ex.leo)** and open the mind map from the root to explore the examples.

### Diagrams and charts

Open [the diagram examples](docs/professional-diagrams.leo) in LeoNSH and preview the root. Each child contains a working example. Use a fenced code block with the language below, then edit the source to update its diagram. For example, change a number in the first child's `series` to move a point on the line.

| Fence language | Input |
| --- | --- |
| `echarts` | Apache ECharts option object in JSON |
| `vega-lite`, `vegalite`, `vega` | Vega-Lite or Vega JSON with inline data |
| `dot`, `graphviz` | Graphviz DOT graph or digraph |
| `plantuml`, `puml` | PlantUML text, with optional `@startuml` and `@enduml` |
| `infographic` | AntV Infographic template and data in its text syntax or JSON |
| `drawio`, `draw.io` | First page of a draw.io XML file or a single `mxGraphModel` |
| `canvas`, `json-canvas`, `jsoncanvas` | JSON Canvas nodes, groups and edges |
| `mermaid` | Mermaid diagram source |

The browser loads engines from LeoNSH on demand and displays static SVG images. No Java installation, Graphviz executable or cloud service is needed. Use literal JSON and inline data. JavaScript callbacks, external datasets, PlantUML includes and online icons are unavailable. Canvas file and URL nodes display their labels. draw.io supports common shapes, connectors and plain labels. Specialized stencils and rich formatting may render differently. If a diagram fails, hover over the message above its source for details and edit the block to retry.

## Compatibility with Leo

Outlines and external files go both ways between Leo NSH and Leo (Python):

- What Leo wrote is read as Leo reads it, and written back unchanged, byte for byte: checked on Leo's own source (`LeoPyRef.leo` and its 360 external files).
- What Leo NSH writes, Leo reads with the same nodes, headlines, bodies and gnxs.
- A file that cannot be written whole (an orphan node, an undefined section) is not written, as in Leo; the log says why, and the `.leo` file keeps the tree.
- A save never replaces an external file that was changed outside since it was read: the log names it, and `refresh-from-disk` or `write-selected-at-file` settles which side wins.
- When the `.leo` file holds the tree of an `@file` node (because its file could not be written) and the file on disk says something else, opening the outline keeps the tree and says so; the same two commands settle it.
- `.leo` files with Windows line ends, external files that start with a byte order mark, and `@file` nodes in `cweb` are read as Leo reads them.
- A node's user attributes (uAs) are kept, and go between `.leo` and `.leojs`: plain values (text, numbers, lists, dicts) as JSON in `uas`, anything else as the hex the `.leo` file had, under `leonsh_pickled`.
- The attributes of the nodes of an `@file` tree, which the outline file does not hold, are kept where Leo keeps them: in `uas` by gnx in `.leojs`, on the tree's root (`descendentVnodeUnknownAttributes`) in `.leo`.
- An outline is saved in the format it was read in: a file that holds JSON stays JSON whatever it is called, and a name that ends in `.leojs` or `.json` is written as JSON.
- An external file that is not there when its outline is opened is named in the log.
- `@auto-md` writes back the file it read: a heading's level is its depth in the outline, with Leo's `placeholder level N` nodes where the file skips a level. `import-file` makes a node for the file where it is (`@clean sub/x.py`; Markdown as `@auto-md`).

Not carried over from Leo: Python scripts and plugins (below), `@shadow`, `@asis`, and Leo's bundled `leoSettings.leo` and plugin configuration. `@auto` uses simpler importers than Leo's.

## Scripts

A node's script is JavaScript or TypeScript (types are dropped, not checked). It runs in an engine that is part of the program; no Python, Node or anything else has to be installed. `@others` and `<< sections >>` are expanded first, as in Leo. A script sees Leo's three names:

```ts
// g: the log, files, paths, the shell
g.es("hello", p.h);
const text: string = g.readFile("notes.txt"); // relative to the outline's directory
g.writeFile("out/notes.txt", text.toUpperCase());

// c: the outline
for (const q of c.all_unique_nodes()) {
  if (q.h.startsWith("TODO")) q.setMarked();
}

// p: the selected node. A position keeps naming its node while others come and go
const child = p.insertAsLastChild("generated");
child.b = "line 1\nline 2\n";
const after = p.insertAfter("next");
c.selectPosition(after);
return p.children().length; // a returned value goes to the log
```

- `p`: `h`, `b`, `gnx`, `children()`, `parent()`, `next()`, `back()`, `subtree()`, `self_and_subtree()`, `level()`, `insertAsLastChild(h)`, `insertAsFirstChild(h)`, `insertAfter(h)`, `insertBefore(h)`, `clone()`, `doDelete()`, `moveOutlineUp()`…, `isMarked()`, `setMarked()`, `isCloned()`, `expand()`, `contract()`, `script`
- `c`: `p`, `all_positions()`, `all_unique_nodes()`, `rootPosition()`, `selectPosition(p)`, `fileName()`, `save()`, `doCommandByName(name)`, `isChanged()`, `config.getString(name)`, `config.getBool(name)`, `config.getInt(name)`, `config.get(name, fallback)`
- `g`: `es()`, `note()`, `warning()`, `error()`, `readFile()`, `writeFile()`, `listDir()`, `os_path_exists()`, `os_path_join()`, `os_path_basename()`, `os_path_dirname()`, `shell(cmd, seconds)` (gets no input; stopped after 60 seconds unless `seconds` says otherwise, 0: never), `execute_shell_commands()`, `findNodeAnywhere(c, h)`, `splitLines()`
- also `print()`, `log()` and `console.log()`

Everything a script changes is one undo step. `@button` and `@command` nodes run the same way. A node that says `@language python` is handed to `python3` (or the program the `python_path` setting names) with a small `g`/`c`/`p` stand-in, if the machine has one; nothing else uses Python. A Python script that is not done after 120 seconds is stopped, and nothing it did is taken.

### Save hooks

Under `@settings`, add `@on-save1` to run before writing and `@on-save2` to run after a save attempt. The shorter names `@save1` and `@save2` work too. Put global hooks in your personal settings file and local hooks in the document. These nodes are a LeoNSH extension using Leo's event names.

```text
@settings
    @on-save1
    @on-save2
```

For example, put this in the **body** of `@on-save2` in a trusted project to run a command when the outline was written.

```js
if (hook.ok) {
  const result = g.shell("python build.py")
  g.es(hook.fileName, result.code, result.stdout, result.stderr)
}
```

The order is global `save1` → local `save1` → write → local `save2` → global `save2`. Hooks in one group run in outline order. `@ignore` skips a branch. Each body is a standalone JavaScript or TypeScript script. Start with `@language python` to use the Python bridge. Hooks receive `g`, `c` and `p` for the document being saved. Use `hook.tag` and `hook.fileName` for the event and destination, including Save As. In Python use `hook["fileName"]` and `hook["ok"]`.

An error thrown in `save1` stops the write. `save2` still runs with `hook.ok` and `hook.error`. The status describes the main outline write. Check Log for separate external file errors. A `save2` error is logged and edits made after writing stay unsaved. Hooks cannot recursively save, open another outline or run the selected node as a script.

Local hooks require approval. **Trust and Save** applies to this tab, the current scripts and the destination. **Skip Local Hooks** saves once without running them. A script calling `c.save()` skips unapproved hooks. Global hooks load at startup and run automatically, so use trusted absolute command paths in global hooks. The loaded personal settings file itself is saved without hooks. Restart to apply changes to global hooks and command scripts.

#### Save actions in a node body

For a node called `abook`, place a directive at the start of a body line. This example logs the number of direct children before each save, even if you are editing a different node.

```text
@language md
@on-save1 g.es(p.h, p.numberOfChildren())
```

For a longer script, write `@on-save1 dosth` and put the script in a node titled `@command dosth` under the same outline’s `@settings`. A matching command takes precedence. Otherwise the rest of the line runs as JavaScript or TypeScript. For Python, start the command body with `@language python`. To run only after a successful save, use a line such as `@on-save2 if (hook.ok) g.es(p.h, "saved")`.

These actions use the same local permission prompt. Changing the expanded command script also requires approval. At each phase the document's settings hooks run before its body actions, which follow outline and line order. Each cloned node runs its actions once. Both `p` and `c.p` refer to the declaring node during its action. LeoNSH restores your selection afterwards.

A line that names its command with `@command`, such as `@on-save1 @command report(1)`, is skipped when this computer has no command of that name. LeoNSH notes it once in **Log** and saves as usual, so an outline shared between computers still saves where a personal command is absent. Such a line needs no approval until the command exists. Without `@command`, an unknown name still runs as a script.

`@ignore` branches and fenced code examples are skipped. Markdown export omits action lines. Keep important actions outside externally regenerated trees, since reimporting changed Markdown can replace nodes and their local directives.

#### Commands with arguments

To make a command available to every outline, put an `@command` node under `@settings` in `~/leo-nsh/mySettings.leo`. For example, create `@command report` with this body and restart LeoNSH.

```js
@language javascript
const [label, limit] = script_args
g.es(label, p.h, p.children().slice(0, limit).map(child => child.h))
```

Run `report("Chapters", 3)` in the minibuffer or put `@on-save1 @command report("Chapters", 3)` on a line in a document body. The minibuffer uses the selected position. The save directive uses the position where the directive is written.

JavaScript, TypeScript and Python commands receive the arguments as `script_args` (also `args`). Use literal JSON values. Single-quoted strings are accepted too. Expressions in the argument list are rejected. Approval for an automatic command includes its script, arguments and any declared output.

The minibuffer and save directives share the same lookup order for script commands. Type part of a name (for example, `to_`) to see the active source in the completion list.

1. The current outline’s `@settings` subtree.
2. The `@settings` subtree in `~/leo-nsh/mySettings.leo`, loaded at startup.
3. Bundled scripts, including `to_md`.

For compatibility, a document’s `@command` outside `@settings` still works when none of these sources defines its name. To override a script for just one document, move its definition under that document’s `@settings`. An `@ignore` branch disables its commands.

To declare an output file, start the script after its language directive with `// @output script_args[0]` (Python uses `# @output script_args[0]`). This makes the first argument a path, shows the resolved destination when asking for approval and exposes it as `script_output`. JavaScript's `g.writeOutput(text)` creates parent directories, writes only changed content and returns whether it wrote the file.

#### Export a subtree as a Markdown document

Keep the ordinary headline `abook` and add these lines to its body. The bundled [to_md script](ext/leonsh-native/scripts/to_md.js) works without configuration. To customize it, put `@language javascript` followed by the script in the body of `@command to_md` under the document’s `@settings` for a local version, or in your personal `@settings` for all documents. Restart after changing a personal script.

```text
@language md
@on-save1 @command to_md("./abook.md")
```

The root headline becomes the YAML document title. The root body follows the title. Direct children start at heading level one and grandchildren at level two. For example, an outline with two children and one grandchild produces this structure.

```markdown
---
title: "abook"
---

# c1
## First section
# c2
```

The script uses `node.isSectionDefinition()` to skip section definitions when building headings. `node.expandedBody()` expands a standalone `<< Topic >>` line with the body of its first matching descendant. Matching follows Leo's case and whitespace rules. Nested and repeated references preserve indentation. Inline mentions and fenced code examples remain literal. An undefined section stops export before the output file is touched.

This is a one-way export. Saving replaces the output file if its contents differ. Reopening the outline never imports edits from that file. Use a dedicated output path. Relative paths start at the destination outline's directory, including on Save As, and follow `@path` directives. Use forward slashes in quoted paths. Review the output path in the local hook prompt before choosing **Trust and Save**.

With `@on-save1`, export runs before the outline write and an export error stops that save. Use `@on-save2 @command to_md("./abook.md")` to export only after the outline was saved successfully. A post-save export error appears in Log. The regular `@auto-md` writer keeps its existing format without adding a title.

## Settings and themes

Settings open with ⌘, (the gear in the toolbar, the app menu, or `show-settings` in the minibuffer). Changes apply at once and are kept between launches.

- **Appearance**: follow the system, light or dark; eleven themes, each with a light and a dark side (Neutral, Leo, Solarized, Nord, GitHub, Gruvbox, Dracula, One, Catppuccin, Tokyo Night, High Contrast); an accent color; and each color of the theme one by one. A theme pasted from shadcn/ui or tweakcn (the `cssVars` JSON, or CSS with `:root` and `.dark`) is added to the list.
- **Editor** includes word wrap, font, size, line height, line numbers, tab width, default language, highlighting, guides, folding, whitespace, rulers, bracket closing and indentation.
- **Outline**: headline size, row height, indentation, icon boxes.
- **Files and scripts** covers session restore, external changes, the node ID format, Leo ID and the Python program for `@language python`.
- **Shortcuts**: press + on a command and then the keys; × removes one; every command goes back to its default.
- **As JSON**: everything that was changed, to edit by hand or carry to another machine.

Use **Settings → Editor → Word wrap**, **View → Word Wrap**, the body context menu or **Alt + Z** to wrap long lines at the editor edge. Resizing the body or opening Preview reflows the display without changing the saved text. The switch updates `@bool body_pane_wraps`. A document's own `@settings` overrides that preference. A nearer `@wrap` or `@nowrap` on a node or ancestor wins, with the headline checked before the body. When an override applies, the menu shows its source and you can still set the personal default in Settings.

LeoNSH creates `~/leo-nsh/mySettings.leo` with an `@settings` root on first startup. On Windows this is `%USERPROFILE%\leo-nsh\mySettings.leo`. Choose **Settings → Open mySettings.leo** to edit the outline. Changes made in Settings are written directly to this file. A document's own `@settings` takes priority while that document is active, followed by personal settings and then built-in defaults.

LeoNSH leaves Leo Editor's `~/.leo/myLeoSettings.leo` alone. To reuse selected preferences, commands or save hooks, copy their nodes under the new `@settings` root, save and restart LeoNSH.

**Settings → Files and scripts → New node IDs (GNX)** controls how LeoNSH assigns IDs to new nodes, including the first node of a new outline. You can also set it under `@settings` in `mySettings.leo` or in an individual outline.

- `@string gnx-kind = uuid` (default) generates a random UUID v4 for each new node. This lets computers sharing a Leo ID create nodes independently.
- `@string gnx-kind = none` uses Leo's traditional `user.YYYYMMDDHHMMSS.sequence` format. The prefix comes from `leo_id`, then `LEOID` or the login name. LeoNSH also accepts `legacy` for this option.

Existing GNXs keep their values, so both formats can coexist in one file. Clones share the original GNX. Pasting an independent copy assigns fresh GNXs while preserving clone relationships within the copy.

To choose a different personal file, set `LEONSH_SETTINGS_FILE` to its full `.leo` or `.leojs` path. An empty value disables the personal file. Legacy LeoNSH preferences from app storage migrate once. The old copy is removed only after a successful migration.

A typical personal outline looks like this.

```text
@settings
    @string theme = nord
    @string color_scheme = dark
    @int editor_font_size = 16
    @bool body_pane_wraps = True
    @color accent_color = #268bd2
```

Changing a setting updates its last matching node, skipping `@ignore` trees. Missing nodes are added under `@settings`. Reset writes the built-in value, preserving the node's GNX, notes and children. Shortcut bindings, color adjustments and custom themes use JSON bodies on `@data leonsh-shortcuts`, `@data leonsh-theme-overrides` and `@data leonsh-custom-themes` respectively.

You can keep the personal outline open. Its tab updates along with the file, leaving unrelated unsaved edits in the tab. If you have edited the same setting, save the outline first. Saving manual setting changes in LeoNSH applies them immediately. Restart after editing global scripts.

Names compare as Leo's do (`tab_width`, `tab-width` and `TabWidth` are one setting), and Leo's own names are kept where Leo has the setting: `tab_width`, `body_pane_wraps`, `target_language`. Four settings are the user's alone and an outline cannot set them: `restore_session`, `check_external_changes`, `leo_id` and `python_path`. Scripts read settings with `c.config`.

The names: `color_scheme` (system, light, dark), `theme`, `accent_color`, `editor_font_family`, `editor_font_size`, `editor_line_height`, `editor_line_numbers`, `body_pane_wraps`, `tab_width`, `target_language`, `editor_syntax_highlighting`, `editor_active_line`, `editor_indent_guides`, `editor_folding`, `editor_show_whitespace`, `editor_rulers`, `editor_auto_close`, `editor_auto_indent`, `editor_scroll_beyond_last_line`, `outline_font_size`, `outline_row_height`, `outline_indent`, `outline_show_icons`.

The colors of syntax highlighting are the editor's own (they follow light and dark, not the theme).

## Usage

Use the [NSH 0.10.1 CLI](https://github.com/longbridge/nsh/releases/tag/v0.10.1) to match the Rust dependencies in `ext/leonsh-native`.

```sh
# Launch native desktop app (macOS AppKit / Windows Win32 / Linux GTK) with hot reload
nsh dev

# Or explicitly target a platform (macos, linux, windows, gpui, web, ios, android, tui)
nsh run --target macos

# Run all Rust unit tests + headless NSH UI E2E tests
nsh test

# Type-check Rust + TSX
nsh check

# Build the development CLI and view the offline command guide
cargo run --locked --manifest-path ext/leonsh-ai/Cargo.toml --bin leonsh -- guide

# Build a desktop distribution on the host platform (Python 3, NSH and Cargo)
python scripts/package.py
```

Use [scripts/package.py](scripts/package.py) for desktop releases. Pass `--nsh path/to/nsh` if needed. It stages the editor, CLI, Skill template, setup guide, examples and license notices under a fresh `target/desktop-*` directory and rebuilds the Windows or Linux archive. The macOS app is ad hoc signed for local use.

The desktop bundle includes the sync server guide, command reference and `to_md.js` for offline reading. Links to source files open the matching GitHub revision, or `main` when packaging from a source archive. Run `python tests/package_docs.py` to check the staged guides and links for all three desktop platforms without building a release.

The app embeds the offline assets in [preview/dist](preview/dist). Only maintainers changing the browser renderer or its dependencies need Node.js. Run the following commands and commit the updated assets together with the source.

```sh
cd preview
npm ci --ignore-scripts
npm test
npm run build
```

## Key Shortcuts

| Action | Shortcut |
| :--- | :--- |
| Command Palette (Minibuffer) | `Cmd/Ctrl + Shift + P` |
| Insert Node / Child | `Cmd/Ctrl + I` / `Cmd/Ctrl + Shift + I` |
| Clone Node | `Cmd/Ctrl + Shift + C` |
| Move Node (Up/Down/Left/Right) | `Alt + Arrow Keys` |
| Toggle Mark | `Cmd/Ctrl + Shift + M` |
| Find & Clone-Find | `Cmd/Ctrl + F` |
| Toggle word wrap | `Alt + Z` |
| Execute Script (JS/TS) | `Cmd/Ctrl + B` |
| Open / Save `.leo` | `Cmd/Ctrl + O` / `Cmd/Ctrl + S` |

## Third-party licenses

- **Leo Editor** ([MIT](third-party-licenses/Leo-Editor-LICENSE.txt)) — The external-file code in [`sentinels.rs`](ext/leonsh-native/src/sentinels.rs) follows Leo’s implementation. The language tables in [`langs.rs`](ext/leonsh-native/src/langs.rs) were generated from Leo’s data. The lion of the app icon ([`assets/app-icon.png`](assets/app-icon.png)) is Leo’s macOS icon, `leo/Icons/leoapp_macos.png`, set on the rounded square of Apple’s icon grid with the letters “nsh” drawn below it.
- **NSH 0.10.1** ([Apache-2.0](third-party-licenses/NSH-LICENSE-APACHE.txt)) — Leo NSH uses the NSH runtime and native UI components.

The browser preview bundles its [dependency notices](preview/dist/licenses.txt.gz). Open **开源许可** under the table of contents to read them. When distributing Leo NSH, include the [third-party license files](third-party-licenses/) with the application.

The minibuffer and XML tests use a pinned [LeoPyRef.leo](tests/fixtures/LeoPyRef.leo) from [Leo Editor at 6721deac79](https://github.com/leo-editor/leo-editor/blob/6721deac79/leo/core/LeoPyRef.leo), covered by the [Leo Editor MIT license](third-party-licenses/Leo-Editor-LICENSE.txt).
