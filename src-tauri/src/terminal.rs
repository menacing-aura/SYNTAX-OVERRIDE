//! Integrated terminal: runs the user's own shell in a real pseudo-terminal.
//!
//! Each session is a local shell process started with the desktop user's
//! permissions. Nothing here opens a network connection: bytes only travel
//! between the PTY and the webview that started the session.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State, Webview};

pub const OUTPUT_EVENT: &str = "terminal://output";
pub const EXIT_EVENT: &str = "terminal://exit";

/// Upper bound on concurrent shells, so a stuck UI can never fork without limit.
pub const MAX_SESSIONS: usize = 16;

struct Session {
    owner: String,
    master: Box<dyn MasterPty + Send>,
    // Own lock per session so a shell that stops reading input never blocks
    // the other terminals (or kill) behind the shared session map.
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    killer: Box<dyn ChildKiller + Send + Sync>,
}

type SessionMap = Arc<Mutex<HashMap<u32, Session>>>;

#[derive(Default)]
pub struct Terminals {
    sessions: SessionMap,
    next_id: AtomicU32,
}

impl Terminals {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<u32, Session>> {
        self.sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn remove(&self, id: u32) -> Option<Session> {
        self.lock().remove(&id)
    }

    /// Kill every shell. Called when the app exits.
    pub fn kill_all(&self) {
        let drained: Vec<Session> = self.lock().drain().map(|(_, session)| session).collect();
        for mut session in drained {
            let _ = session.killer.kill();
        }
    }

    /// Kill the shells a webview started, e.g. when it reloads and loses its tabs.
    pub fn kill_owned_by(&self, owner: &str) {
        let mut sessions = self.lock();
        let ids: Vec<u32> = sessions
            .iter()
            .filter(|(_, session)| session.owner == owner)
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            if let Some(mut session) = sessions.remove(&id) {
                let _ = session.killer.kill();
            }
        }
    }

    pub fn len(&self) -> usize {
        self.lock().len()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellSpec {
    pub program: String,
    pub args: Vec<String>,
}

/// Pick the user's default shell from environment values.
///
/// `env` looks up a variable, `exists` checks a path; both are injected so the
/// choice can be tested on any platform.
pub fn resolve_shell(
    windows: bool,
    macos: bool,
    env: impl Fn(&str) -> Option<String>,
    exists: impl Fn(&str) -> bool,
) -> ShellSpec {
    let non_empty = |key: &str| {
        env(key)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };

    if windows {
        if let Some(root) = non_empty("SystemRoot") {
            let powershell = format!("{root}\\System32\\WindowsPowerShell\\v1.0\\powershell.exe");
            if exists(&powershell) {
                return ShellSpec {
                    program: powershell,
                    args: vec!["-NoLogo".into()],
                };
            }
        }
        let cmd = non_empty("COMSPEC").unwrap_or_else(|| "cmd.exe".into());
        return ShellSpec {
            program: cmd,
            args: vec![],
        };
    }

    let program = non_empty("SHELL")
        .filter(|shell| exists(shell))
        .or_else(|| {
            ["/bin/bash", "/bin/sh"]
                .iter()
                .find(|p| exists(p))
                .map(|p| p.to_string())
        })
        .unwrap_or_else(|| "/bin/sh".into());
    // macOS terminals start login shells so the user's profile (PATH, brew…) loads.
    let args = if macos { vec!["-l".into()] } else { vec![] };
    ShellSpec { program, args }
}

fn default_shell() -> ShellSpec {
    resolve_shell(
        cfg!(windows),
        cfg!(target_os = "macos"),
        |key| std::env::var(key).ok(),
        |path| Path::new(path).is_file(),
    )
}

/// Working directory: the requested folder when it is a real directory, else home.
pub fn resolve_cwd(
    requested: Option<&str>,
    home: Option<PathBuf>,
    is_dir: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    requested
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .filter(|path| is_dir(path))
        .or_else(|| home.filter(|path| is_dir(path)))
}

fn home_dir() -> Option<PathBuf> {
    let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

pub fn clamp_size(cols: u32, rows: u32) -> PtySize {
    PtySize {
        cols: cols.clamp(2, 1000) as u16,
        rows: rows.clamp(1, 500) as u16,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// Decode a chunk of PTY output, carrying an incomplete UTF-8 sequence over to
/// the next chunk instead of mangling it. Invalid bytes become U+FFFD.
pub fn decode_utf8(pending: &mut Vec<u8>, chunk: &[u8]) -> String {
    pending.extend_from_slice(chunk);
    let mut out = String::new();
    let mut rest: &[u8] = pending;
    loop {
        match std::str::from_utf8(rest) {
            Ok(text) => {
                out.push_str(text);
                rest = &[];
                break;
            }
            Err(error) => {
                let valid = error.valid_up_to();
                out.push_str(std::str::from_utf8(&rest[..valid]).unwrap_or_default());
                match error.error_len() {
                    Some(bad) => {
                        out.push('\u{FFFD}');
                        rest = &rest[valid + bad..];
                    }
                    None => {
                        rest = &rest[valid..];
                        break;
                    }
                }
            }
        }
    }
    let leftover = rest.to_vec();
    *pending = leftover;
    out
}

#[derive(Clone, Serialize)]
struct OutputPayload {
    id: u32,
    data: String,
}

#[derive(Clone, Serialize)]
struct ExitPayload {
    id: u32,
    code: Option<u32>,
}

#[derive(Serialize)]
pub struct SpawnedTerminal {
    id: u32,
    shell: String,
    cwd: Option<String>,
}

fn editor_only(caller: &Webview) -> Result<(), String> {
    if caller.label() == "main" {
        Ok(())
    } else {
        Err("The terminal is available only to the editor window.".into())
    }
}

// Commands are async so Tauri runs them off the UI thread.
#[tauri::command]
pub async fn terminal_spawn(
    caller: Webview,
    app: AppHandle,
    state: State<'_, Terminals>,
    cols: u32,
    rows: u32,
    cwd: Option<String>,
) -> Result<SpawnedTerminal, String> {
    editor_only(&caller)?;
    if state.len() >= MAX_SESSIONS {
        return Err(format!("Too many terminals open (limit {MAX_SESSIONS})."));
    }

    let shell = default_shell();
    let workdir = resolve_cwd(cwd.as_deref(), home_dir(), Path::is_dir);

    let pair = native_pty_system()
        .openpty(clamp_size(cols, rows))
        .map_err(|e| format!("Could not open a pseudo-terminal: {e}"))?;

    let mut command = CommandBuilder::new(&shell.program);
    command.args(&shell.args);
    if let Some(dir) = &workdir {
        command.cwd(dir);
    }
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    command.env("TERM_PROGRAM", "SyntaxOverride");

    let mut child = pair
        .slave
        .spawn_command(command)
        .map_err(|e| format!("Could not start {}: {e}", shell.program))?;
    // The child holds its own handle; ours must close so EOF arrives when it exits.
    drop(pair.slave);

    let reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
    let killer = child.clone_killer();

    let id = state.next_id.fetch_add(1, Ordering::Relaxed) + 1;
    let owner = caller.label().to_string();
    state.lock().insert(
        id,
        Session {
            owner: owner.clone(),
            master: pair.master,
            writer: Arc::new(Mutex::new(writer)),
            killer,
        },
    );

    // Waiter: reaps the shell, then drops the PTY so the reader sees EOF
    // (required on Windows, where ConPTY stays open until the master closes).
    let (code_tx, code_rx) = mpsc::channel::<Option<u32>>();
    let sessions = state.sessions.clone();
    std::thread::Builder::new()
        .name(format!("terminal-{id}-wait"))
        .spawn(move || {
            let code = child.wait().ok().map(|status| status.exit_code());
            let _ = code_tx.send(code);
            let removed = sessions
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&id);
            drop(removed);
        })
        .map_err(|e| e.to_string())?;

    // Reader: streams output to the webview that owns the session.
    std::thread::Builder::new()
        .name(format!("terminal-{id}-read"))
        .spawn(move || pump_output(app, owner, id, reader, code_rx))
        .map_err(|e| e.to_string())?;

    Ok(SpawnedTerminal {
        id,
        shell: shell.program,
        cwd: workdir.map(|dir| dir.display().to_string()),
    })
}

fn pump_output(
    app: AppHandle,
    owner: String,
    id: u32,
    mut reader: Box<dyn Read + Send>,
    code_rx: mpsc::Receiver<Option<u32>>,
) {
    let mut buffer = [0u8; 8192];
    let mut pending = Vec::new();
    loop {
        match reader.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let data = decode_utf8(&mut pending, &buffer[..n]);
                if !data.is_empty() {
                    let _ = app.emit_to(owner.as_str(), OUTPUT_EVENT, OutputPayload { id, data });
                }
            }
        }
    }
    if !pending.is_empty() {
        let data = String::from_utf8_lossy(&pending).into_owned();
        let _ = app.emit_to(owner.as_str(), OUTPUT_EVENT, OutputPayload { id, data });
    }
    let code = code_rx.recv_timeout(Duration::from_secs(3)).ok().flatten();
    let _ = app.emit_to(owner.as_str(), EXIT_EVENT, ExitPayload { id, code });
}

#[tauri::command]
pub async fn terminal_write(
    caller: Webview,
    state: State<'_, Terminals>,
    id: u32,
    data: String,
) -> Result<(), String> {
    editor_only(&caller)?;
    let writer = {
        let sessions = state.lock();
        let session = sessions.get(&id).ok_or("Terminal is no longer running.")?;
        session.writer.clone()
    };
    let mut writer = writer
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    writer
        .write_all(data.as_bytes())
        .map_err(|e| e.to_string())?;
    writer.flush().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn terminal_resize(
    caller: Webview,
    state: State<'_, Terminals>,
    id: u32,
    cols: u32,
    rows: u32,
) -> Result<(), String> {
    editor_only(&caller)?;
    let sessions = state.lock();
    let session = sessions.get(&id).ok_or("Terminal is no longer running.")?;
    session
        .master
        .resize(clamp_size(cols, rows))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn terminal_kill(
    caller: Webview,
    state: State<'_, Terminals>,
    id: u32,
) -> Result<(), String> {
    editor_only(&caller)?;
    if let Some(mut session) = state.remove(id) {
        let _ = session.killer.kill();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |key| map.get(key).cloned()
    }

    #[test]
    fn unix_uses_shell_env() {
        let spec = resolve_shell(false, false, env_of(&[("SHELL", "/usr/bin/zsh")]), |_| true);
        assert_eq!(
            spec,
            ShellSpec {
                program: "/usr/bin/zsh".into(),
                args: vec![]
            }
        );
    }

    #[test]
    fn unix_falls_back_to_bash_when_shell_missing_or_gone() {
        let only_bash = |p: &str| p == "/bin/bash";
        assert_eq!(
            resolve_shell(false, false, env_of(&[]), only_bash).program,
            "/bin/bash"
        );
        let spec = resolve_shell(false, false, env_of(&[("SHELL", "/nope/fish")]), only_bash);
        assert_eq!(spec.program, "/bin/bash");
        assert_eq!(
            resolve_shell(false, false, env_of(&[("SHELL", " ")]), |_| false).program,
            "/bin/sh"
        );
    }

    #[test]
    fn macos_starts_login_shell() {
        let spec = resolve_shell(false, true, env_of(&[("SHELL", "/bin/zsh")]), |_| true);
        assert_eq!(spec.args, vec!["-l".to_string()]);
    }

    #[test]
    fn windows_prefers_powershell_then_comspec() {
        let env = env_of(&[
            ("SystemRoot", "C:\\Windows"),
            ("COMSPEC", "C:\\Windows\\system32\\cmd.exe"),
        ]);
        let spec = resolve_shell(true, false, &env, |_| true);
        assert!(spec.program.ends_with("powershell.exe"));
        let spec = resolve_shell(true, false, &env, |_| false);
        assert_eq!(spec.program, "C:\\Windows\\system32\\cmd.exe");
        assert_eq!(
            resolve_shell(true, false, env_of(&[]), |_| false).program,
            "cmd.exe"
        );
    }

    #[test]
    fn cwd_prefers_existing_project_then_home() {
        let home = Some(PathBuf::from("/home/me"));
        let dirs = |p: &Path| p == Path::new("/home/me") || p == Path::new("/work/app");
        assert_eq!(
            resolve_cwd(Some("/work/app"), home.clone(), dirs),
            Some("/work/app".into())
        );
        assert_eq!(
            resolve_cwd(Some("/gone"), home.clone(), dirs),
            Some("/home/me".into())
        );
        assert_eq!(
            resolve_cwd(None, home.clone(), dirs),
            Some("/home/me".into())
        );
        assert_eq!(resolve_cwd(Some(""), None, dirs), None);
    }

    #[test]
    fn size_is_clamped() {
        let size = clamp_size(0, 0);
        assert_eq!((size.cols, size.rows), (2, 1));
        let size = clamp_size(100_000, 100_000);
        assert_eq!((size.cols, size.rows), (1000, 500));
    }

    #[test]
    fn utf8_split_across_chunks_is_kept_whole() {
        let bytes = "héllo ✓".as_bytes();
        let mut pending = Vec::new();
        let mut text = String::new();
        for byte in bytes {
            text.push_str(&decode_utf8(&mut pending, std::slice::from_ref(byte)));
        }
        assert_eq!(text, "héllo ✓");
        assert!(pending.is_empty());
    }

    #[test]
    fn invalid_utf8_is_replaced_not_dropped() {
        let mut pending = Vec::new();
        assert_eq!(decode_utf8(&mut pending, b"a\xffb"), "a\u{FFFD}b");
        assert!(pending.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn real_pty_runs_a_shell_command() {
        let pair = native_pty_system().openpty(clamp_size(80, 24)).unwrap();
        let mut command = CommandBuilder::new("/bin/sh");
        command.args(["-c", "printf 'hi-from-pty'; exit 3"]);
        let mut child = pair.slave.spawn_command(command).unwrap();
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().unwrap();
        let mut output = Vec::new();
        let mut buf = [0u8; 1024];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => output.extend_from_slice(&buf[..n]),
            }
            if String::from_utf8_lossy(&output).contains("hi-from-pty") {
                break;
            }
        }
        assert!(String::from_utf8_lossy(&output).contains("hi-from-pty"));
        assert_eq!(child.wait().unwrap().exit_code(), 3);
    }
}
