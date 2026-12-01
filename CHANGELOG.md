# Changelog

## v0.5.0 (2026-11-30, pre-release)

### Added
- **Hunk Picker.** Every file proposal (preset override, Fix with Override, AI Fix) opens with a rail listing each edit as its own hunk. Keep or skip hunks (J/K to move, X to toggle, Keep all / Skip all); the diff shows only what will be applied, and **Apply N of M** writes just the kept edits. Partial applies are labelled in TimeShift checkpoints.
- **Integrated terminal.** Ctrl+` (or **Terminal** in the top bar) opens your own shell in a real PTY under the editor, with tabs, resizing and copy/paste. Shells are killed when their tab closes, the window reloads, or the app quits.
- **AI Fix.** Ctrl+K (or **AI Fix** in the top bar) sends the open file and your instruction to Spexcon Code Assist (`https://spexcon.conake.com/api/code-fix`, currently the Gemma 4 backup on Cloudflare Workers AI). The result opens in the diff and Hunk Picker; nothing changes until you apply. No API key, no telemetry.

### Changed
- Tauri commands are now declared in `src-tauri/build.rs` and each one is allowed explicitly for the editor webview in `capabilities/default.json`.
- The app's CSP allows `connect-src https://spexcon.conake.com` for AI Fix.
- Linux release packages are built on Ubuntu 22.04 and need glibc 2.35+.

### Carried over from v0.4.0
Run Center, Live Preview, Override Radar, Fix with Override (OpenAI, your key) and TimeShift checkpoints.

## v0.4.0
TimeShift checkpoints, Override Radar, Run Center with Live Preview, Fix with Override, Rust backend.
