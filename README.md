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

The v0.2.0 Debian package targets Linux x64 with glibc 2.39 or newer and GTK 3 and WebKitGTK 4.1.

## Roadmap

1. Pluggable AI providers
2. Project-wide overrides
3. Saved rules and reusable override packs
4. CLI and extension integrations

## Status

Early development. Interfaces and project structure may change rapidly.
