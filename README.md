# SYNTAX // OVERRIDE

> Rewrite the rules. Not the whole project.

Syntax Override is a desktop code-transformation studio built around a simple workflow:

**Open code → describe an override → inspect the diff → apply or reject it.**

## v0.1

The first milestone focuses on the core interaction before connecting an AI provider:

- Monaco-powered code editor
- Override command bar
- Before/after diff preview
- Hunk Picker: keep or skip each edit of an override before applying it
- AI Fix: Spexcon Code Assist proposes a fix, reviewed in the Hunk Picker
- Apply, reject, and undo controls
- Saved override presets
- Tauri desktop shell
- React + TypeScript frontend

The initial demo transformer is deterministic on purpose. It lets the editor/diff/apply flow be tested without storing API keys or sending code anywhere.

## Hunk Picker

An override rarely gets everything right. When a proposal opens in the diff, the **Hunk Picker** rail lists every edit it makes as a separate hunk. Adjacent edits are split apart when their lines pair up, so a rewritten line next to a deleted one can be decided on its own.

- Toggle **KEEP / SKIP** on any hunk, or use **Keep all** / **Skip all**.
- The Monaco diff always shows exactly what will be applied: skipped hunks drop out of it.
- Click a hunk (or press **J** / **K**) to jump the diff to it; press **X** to keep or skip the focused hunk.
- **Apply N of M** writes only the kept edits. **Undo** restores the source from before the apply.

Try it with the **Full Sweep** saved override, which produces four hunks on the demo file.

The model lives in `src/hunks.ts` and has no dependencies. `npm test` runs its tests with Node's built-in test runner.

## AI Fix

Press **Ctrl+K** (or **⌘K**), or click **AI Fix** in the top bar, and type what should change. AI Fix sends the current file and your instruction to Spexcon Code Assist, then opens the returned file as a normal proposal: the diff and the Hunk Picker show every edit, and nothing touches your source until you **Apply**.

- Backend: `https://spexcon.conake.com/api/code-fix`, set in one constant, `AI_FIX_ENDPOINT` in `src/aiFix.ts`. For now it runs on Conake's Cloudflare Workers AI backup (Google Gemma 4), labelled **Spexcon Code Assist · Gemma 4 backup** in the panel.
- No API keys and no telemetry. The only network request is the one you start; the file is sent once per AI Fix.
- Limits: files up to 24,000 characters, instructions up to 2,000, and 20 requests per hour per network. Errors and rate limits show in the panel.
- **Esc** cancels a running request or closes the panel. Ctrl+K takes priority over Monaco's Ctrl+K chord shortcuts.
- Everything else (the demo override engine, presets) still runs locally.

![AI Fix proposal reviewed in the Hunk Picker](docs/screenshots/ai-fix.png)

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

Tests (Node 22.18 or newer):

```bash
npm test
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
