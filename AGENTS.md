# Syntax Override

Syntax Override is the desktop code-transformation IDE from Conake Studios. It uses Tauri, React, TypeScript, and Monaco. The IDE and its official site at syntaxoverride.conake.com are separate from the Conake Extension Store.

## Project rules

- Always show the diff for every proposed source edit. Only apply a project proposal when the user explicitly selects Apply. Keep Reject available.
- Run proposal tests in a separate project copy. Show the actual command and result. Run relevant checks before recommending Apply.
- Preserve existing editor saves, presets, undo, and Monaco diff review. Multi-file proposals need a reviewable diff for each affected file.
- Keep Run Center and Live Preview working for Vite, React, Next.js, Node.js, Python, and plain HTML/CSS/JS. Route crash suggestions through Fix with Override and the diff.
- Keep project scans local and scope native commands to the open workspace. Show which files will be shared before requesting an AI edit. Never store or expose provider keys.
- Record saved overrides in local TimeShift checkpoints. Preview, compare, and reverse edits through explicit review. Keep the state before a restore available for recovery.
- Preserve the dark navy, violet, and blue interface. Keep errors readable, controls keyboard accessible, and motion optional.
- Execute the relevant frontend and Rust tests and the desktop build. Report only checks that ran.
