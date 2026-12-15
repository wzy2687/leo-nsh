# Leo NSH

A native Rust + [NSH (Native Shell)](https://github.com/longbridge/nsh) rewrite of **Leo Editor**'s core outline, literate programming, and editing workflow.

## Architecture

- **Rust Core Engine (`ext/leonsh-native/`)**: Zero Python/PyQt dependencies, exposed to TSX via `#[native_module("leonsh-native")]`:
  - `src/model.rs`: DAG outline (`VNode`, index-path `Position`, live **Clones** with DAG cycle protection, Hoist/De-hoist, node marks, dirty tracking, `@language` inheritance)
  - `src/xml.rs`: Lossless `.leo` XML (`file_format="2"`) parser & serializer (verified round-trip against `LeoPyRef.leo`)
  - `src/undo.rs`: Unified Undo/Redo manager covering outline mutations and coalesced text edits
  - `src/find.rs`: Global headline/body search, clone-safe Replace All, and **Clone-Find** (`Found:` live-clone organizer)
  - `src/atfile.rs`: Literate programming expansion (`@others`, `<< section >>`) and external file sync (`@edit`, `@file` with Leo v5 sentinels, `@clean` sentinel-free diff sync)
- **Native UI (`App.tsx`, `src/types.ts`)**:
  - Three-pane resizable IDE (`ResizablePanelGroup`): virtualized Outline `Tree`, native `Editor` with syntax highlighting/line numbers/folding, and Log / Find & Clone-Find / Composed Preview bottom pane
  - Native Command Palette / Minibuffer (`Command` + `Dialog`, `Cmd/Ctrl+Shift+P`)
  - Native desktop application menu (`Menu.setApplicationMenu`) and keymap bindings
  - Built-in JS script execution (`Cmd/Ctrl+B`) powered by QuickJS

## Usage

```sh
# Launch native desktop app (macOS AppKit / Windows Win32 / Linux GTK) with hot reload
nsh dev

# Or explicitly target a platform (macos, linux, windows, gpui, web, ios, android, tui)
nsh run --target macos

# Run all Rust unit tests + headless NSH UI E2E tests
nsh test

# Type-check Rust + TSX
nsh check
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
| Execute Script (JS) | `Cmd/Ctrl + B` |
| Open / Save `.leo` | `Cmd/Ctrl + O` / `Cmd/Ctrl + S` |
