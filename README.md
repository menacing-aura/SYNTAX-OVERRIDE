# SYNTAX // OVERRIDE

> Rewrite the rules. Not the whole project.

Syntax Override is a desktop code-transformation studio built around a simple workflow:

**Open code → describe an override → inspect the diff → apply or reject it.**

## What's new in v0.5.0

- **Hunk Picker**: keep or skip each edit of any proposal before it touches your file.
- **Integrated terminal**: your own shell in a real PTY, right under the editor (Ctrl+`).
- **AI Fix**: Ctrl+K sends the open file to Spexcon Code Assist (Gemma 4 backup) and opens the result in the Hunk Picker.
- Everything from v0.4: Run Center, Live Preview, Override Radar, Fix with Override and TimeShift.

See [CHANGELOG.md](CHANGELOG.md) for details.

## Install (Linux x64)

Download the AppImage or the `.deb` from the [v0.5.0 release](https://github.com/menacing-aura/SYNTAX-OVERRIDE/releases/tag/v0.5.0) and check it against `SHA256SUMS`.

```bash
sha256sum -c SHA256SUMS --ignore-missing
# AppImage
chmod +x syntax-override_0.5.0_amd64.AppImage && ./syntax-override_0.5.0_amd64.AppImage
# or Debian / Ubuntu / Linux Mint
sudo apt install ./syntax-override_0.5.0_amd64.deb
```

Requires glibc 2.35 or newer (Ubuntu 22.04+, Linux Mint 21+, Debian 12+) with GTK 3 and WebKitGTK 4.1. The AppImage needs FUSE 2 (`libfuse2`/`libfuse2t64`); without it, run it with `--appimage-extract-and-run`.

## Live Preview and Run Center

Open a local project folder in the desktop app, then select **Run**. Syntax Override detects Vite, React, Next.js, Node.js, Python and static HTML projects. It uses the project's scripts and installed tools. Install any dependencies the project requires before running it. The editor saves to disk when you select **Save**.

The Run Center shows the command, active process, local port, logs and exit status. The **Preview** tab displays a local HTTP app in an isolated webview, with desktop, tablet and mobile sizes. Command-line programs show their output in the Run Center. Web servers should log their local address or port so Syntax Override can find them.

| Shortcut | Action |
| --- | --- |
| Ctrl+Enter | Run project |
| Ctrl+Shift+Enter | Restart project |
| Ctrl+Shift+P | Open Preview |
| Ctrl+Shift+X | Stop process |

**Fix with Override** shows recent errors and relevant files before sending them to OpenAI with a key you provide for the request. A suggestion opens in the Monaco diff. Select **Apply** to accept it in the editor, then **Save** to write it to disk. The original local presets remain available from the Override command bar.

## Override Radar

1. Open a project folder and select **Radar → Scan Project**. Radar refreshes as saved files change while the tab is open.
2. Enter a change or focus a file to see its imports and the files and tests that depend on it. Select a node, symbol, or finding to jump to that file in Monaco.
3. Choose the files to share and select **Generate Override**. Review the instruction and selected contents, then provide an OpenAI API key to request a proposal.
4. Review each changed file in the diff. **Run tests** uses a temporary copy with the proposed edits. **Apply changes** writes the reviewed edits to the project. **Reject** discards the proposal.

Syntax and symbol analysis covers JavaScript, TypeScript, JSX, TSX, and Python. Radar also links HTML and CSS assets and lists dependencies declared in supported package manifests. Duplicate bodies and possibly unused declarations are static findings. Impact follows resolvable imports and cannot account for computed imports or runtime configuration.

Proposal tests detect a package test script, pytest, or Cargo. They use the installed tools and run with normal local process permissions. Proposals edit existing selected files and support up to eight files per request.

## TimeShift

Open **Timeline** to see local checkpoints from applied Radar proposals and saved file overrides. Each records the saved diff, prompt, model, proposal test outcome, Run Center status at save time, and estimated affected files from Radar.

- **Preview state** shows captured files before or after a checkpoint in a read-only editor.
- **Compare** shows changed files, line changes, additions to dependency manifests, and changes in syntax error counts.
- **Review restore** shows the file operations before you approve them. TimeShift records a recovery checkpoint before applying the restore.
- **Undo this change** prepares a reverse edit using the current file and both saved versions. It combines separate later edits and asks you to review overlaps.
- **Branch from here** exports the selected snapshot to a new experiment folder outside the open project.

Checkpoints use local application data and preserve supported text contents. They skip hidden files, binary files, symlinks, dependency folders, and generated output. Regular captures support up to 6,000 files and 48 MiB of text, with a 2 MiB limit per file. When a capture is partial, restore applies only the captured files.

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

## Integrated terminal

Press **Ctrl+`** (or the **Terminal** button in the top bar) to open a terminal panel at the bottom of the window, like VS Code.

- Runs your own shell in a real pseudo-terminal: `$SHELL` on Linux and macOS (falls back to `/bin/bash`; macOS starts it as a login shell), Windows PowerShell on Windows (falls back to `%COMSPEC%` / `cmd.exe`).
- Starts in your home folder.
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
- xterm.js + portable-pty (terminal)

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

## Checks

```bash
npm test
npm run build
cargo test --locked --manifest-path src-tauri/Cargo.toml
```

The release packages target Linux x64 with glibc 2.35 or newer and GTK 3 and WebKitGTK 4.1. Release builds run on GitHub Actions (`.github/workflows/release-linux.yml`, Ubuntu 22.04).

## Roadmap

1. Pluggable AI providers
2. More analysis languages
3. Saved rules and reusable override packs
4. CLI and extension integrations

## Status

Early development. Interfaces and project structure may change rapidly.
