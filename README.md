# SYNTAX // OVERRIDE

> Rewrite the rules. Not the whole project.

Syntax Override is a desktop code-transformation studio built around a simple workflow:

**Open code → describe an override → inspect the diff → apply or reject it.**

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

## Checks

```bash
npm test
npm run build
cargo test --locked --manifest-path src-tauri/Cargo.toml
```

The Debian package targets Linux x64 with glibc 2.39 or newer and GTK 3 and WebKitGTK 4.1.

## Roadmap

1. Pluggable AI providers
2. More analysis languages
3. Saved rules and reusable override packs
4. CLI and extension integrations

## Status

Early development. Interfaces and project structure may change rapidly.
