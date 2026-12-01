# SYNTAX // OVERRIDE

> Rewrite the rules. Not the whole project.

Syntax Override is a desktop code-transformation studio built around a simple workflow:

**Open code → describe an override → inspect the diff → apply or reject it.**

## v0.1

The first milestone focuses on the core interaction before connecting an AI provider:

- Monaco-powered code editor
- Override command bar
- Before/after diff preview
- Apply, reject, and undo controls
- Saved override presets
- Tauri desktop shell
- React + TypeScript frontend

The initial demo transformer is deterministic on purpose. It lets the editor/diff/apply flow be tested without storing API keys or sending code anywhere.

## Integrated terminal

Press **Ctrl+`** (or the **Terminal** button in the top bar) to open a terminal panel at the bottom of the window, like VS Code.

- Runs your own shell in a real pseudo-terminal: `$SHELL` on Linux and macOS (falls back to `/bin/bash`; macOS starts it as a login shell), Windows PowerShell on Windows (falls back to `%COMSPEC%` / `cmd.exe`).
- Starts in your home folder (it will follow the open project folder once folder opening lands).
- Multiple tabs (`+`), drag the top edge to resize, Ctrl+Shift+C / Ctrl+Shift+V to copy and paste.
- Closing a tab, reloading the window, or quitting the app kills that shell.
- Desktop only: in a plain browser (`npm run dev`) the panel explains that it needs the desktop app. For UI work, `npm run dev` and open `/?mockTerminal` to get a clearly labelled fake shell.

**Security:** the terminal is a normal local shell running with your user's permissions — anything you type runs on your machine exactly as it would in your system terminal. Nothing is sent over the network; only the editor window is allowed to call the terminal commands (see `src-tauri/capabilities/default.json`).

## Stack

- Tauri 2
- React
- TypeScript
- Vite
- Monaco Editor

## Run locally

```bash
npm install
npm run dev
```

Desktop development:

```bash
npm run tauri dev
```

## Roadmap

1. Core editor + diff workflow
2. Open/save real local files through Tauri
3. Pluggable AI providers
4. Project-wide overrides
5. Saved rules and reusable override packs
6. CLI and extension integrations

## Status

Early development. Interfaces and project structure may change rapidly.
