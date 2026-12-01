// DEV-ONLY fake shell for previewing the panel in a browser (`npm run dev`,
// then open /?mockTerminal). It runs nothing: it echoes keystrokes and answers
// a few canned commands. Never bundled into the desktop code path.
import type { ExitEvent, OutputEvent, TerminalBackend } from "./backend";

const outputHandlers = new Set<(event: OutputEvent) => void>();
const exitHandlers = new Set<(event: ExitEvent) => void>();
const lines = new Map<number, string>();
let nextId = 1;

const prompt = "\x1b[38;2;124;143;255mdev@syntax-override\x1b[0m:\x1b[38;2;101;214;155m~/playground\x1b[0m$ ";

function emit(id: number, data: string) {
  queueMicrotask(() => outputHandlers.forEach((handler) => handler({ id, data })));
}

function respond(command: string): string {
  switch (command.trim()) {
    case "":
      return "";
    case "ls":
      return "README.md  package.json  src  src-tauri  tsconfig.json\r\n";
    case "pwd":
      return "/home/dev/playground\r\n";
    case "git status":
      return "On branch feature/terminal\r\nnothing to commit, working tree clean\r\n";
    default:
      return `\x1b[33mmock shell:\x1b[0m '${command.trim()}' is not run in the browser preview\r\n`;
  }
}

export const mockBackend: TerminalBackend = {
  kind: "mock",
  async spawn() {
    const id = nextId++;
    lines.set(id, "");
    emit(
      id,
      "\x1b[2m[MOCK BACKEND — browser dev preview, no real shell is running]\x1b[0m\r\n" + prompt
    );
    return { id, shell: "/bin/mock-bash", cwd: "/home/dev/playground" };
  },
  async write(id, data) {
    let line = lines.get(id) ?? "";
    for (const char of data) {
      if (char === "\r") {
        emit(id, "\r\n" + respond(line) + prompt);
        if (line.trim() === "exit") {
          queueMicrotask(() => exitHandlers.forEach((handler) => handler({ id, code: 0 })));
        }
        line = "";
      } else if (char === "\x7f") {
        if (line) {
          line = line.slice(0, -1);
          emit(id, "\b \b");
        }
      } else if (char >= " ") {
        line += char;
        emit(id, char);
      }
    }
    lines.set(id, line);
  },
  async resize() {},
  async kill(id) {
    lines.delete(id);
  },
  async onOutput(handler) {
    outputHandlers.add(handler);
    return () => outputHandlers.delete(handler);
  },
  async onExit(handler) {
    exitHandlers.add(handler);
    return () => exitHandlers.delete(handler);
  }
};
