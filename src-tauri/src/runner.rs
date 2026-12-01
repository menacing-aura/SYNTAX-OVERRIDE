use crate::{
    project::{self, Launch, Plan},
    static_server::StaticServer,
    workspace::{self, Workspace},
};
use command_group::{CommandGroup, GroupChild};
use regex::Regex;
use serde::Serialize;
use std::{
    collections::VecDeque,
    io::Read,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream},
    process::{Command, Stdio},
    sync::{Arc, Mutex, OnceLock},
    thread,
    time::Duration,
};

const MAX_LOGS: usize = 450;
const MAX_LINE: usize = 4000;
const MAX_LOG_BYTES: usize = 128_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Idle,
    Running,
    Exited,
    Failed,
    Stopped,
}

#[derive(Clone, Serialize)]
pub struct Log {
    pub seq: u64,
    pub stream: &'static str,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Address {
    scheme: &'static str,
    ip: IpAddr,
    port: u16,
}

impl Address {
    fn ipv4(port: u16) -> Self {
        Self {
            scheme: "http",
            ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port,
        }
    }

    fn url(&self) -> String {
        format!("{}://{}/", self.scheme, SocketAddr::new(self.ip, self.port))
    }

    fn ready(&self) -> bool {
        TcpStream::connect_timeout(
            &SocketAddr::new(self.ip, self.port),
            Duration::from_millis(45),
        )
        .is_ok()
    }
}

fn address_in(text: &str) -> Option<Address> {
    static URL: OnceLock<Regex> = OnceLock::new();
    static PORT: OnceLock<Regex> = OnceLock::new();
    let url = URL.get_or_init(|| Regex::new(r"(?i)\b(https?)://(localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1?\]):([0-9]{1,5})(?:[^0-9]|$)").unwrap());
    if let Some(parts) = url.captures(text) {
        let scheme = if parts[1].eq_ignore_ascii_case("https") {
            "https"
        } else {
            "http"
        };
        let ip = if parts[2].starts_with('[') {
            IpAddr::V6(Ipv6Addr::LOCALHOST)
        } else {
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        };
        let port = parts[3].parse::<u16>().ok().filter(|port| *port != 0)?;
        return Some(Address { scheme, ip, port });
    }
    let port = PORT.get_or_init(|| Regex::new(r"(?i)\b(?:listen(?:ing)?|running|serving|started)\b[^\r\n]{0,100}?\b(?:port\s*[:=]?\s*|on\s+)([0-9]{1,5})\b").unwrap());
    let parts = port.captures(text)?;
    parts[1]
        .parse::<u16>()
        .ok()
        .filter(|port| *port != 0)
        .map(Address::ipv4)
}

#[derive(Default)]
struct LogBuffer {
    seq: u64,
    revision: u64,
    lines: VecDeque<Log>,
    bytes: usize,
    address: Option<Address>,
    failure_detail: Option<String>,
}

impl LogBuffer {
    fn add(&mut self, stream: &'static str, message: &str) {
        static ANSI: OnceLock<Regex> = OnceLock::new();
        let stripped = ANSI
            .get_or_init(|| Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]").unwrap())
            .replace_all(message, "");
        let text: String = stripped
            .chars()
            .filter(|c| !c.is_control() || *c == '\t')
            .take(MAX_LINE)
            .collect();
        if text.trim().is_empty() {
            return;
        }
        if self.address.is_none() {
            self.address = address_in(&text);
        }
        if stream == "stderr" {
            static DIAGNOSTIC: OnceLock<Regex> = OnceLock::new();
            let diagnostic = DIAGNOSTIC.get_or_init(|| {
                Regex::new(r"(?i)^(?:[\w.]*(?:error|exception)|fatal)(?:\s*\[[\w-]+\])?\s*:")
                    .unwrap()
            });
            if diagnostic.is_match(text.trim_start()) {
                self.failure_detail = Some(text.trim_start().chars().take(320).collect());
            }
        }
        self.seq += 1;
        self.bytes += text.len();
        self.lines.push_back(Log {
            seq: self.seq,
            stream,
            text,
        });
        while self.lines.len() > MAX_LOGS || self.bytes > MAX_LOG_BYTES {
            if let Some(line) = self.lines.pop_front() {
                self.bytes -= line.text.len();
            }
        }
    }
}

enum Execution {
    Child(GroupChild),
    Static { _server: StaticServer },
}

impl Execution {
    fn stop(self) -> Result<(), String> {
        if let Self::Child(mut child) = self {
            if let Err(error) = child.kill() {
                if child
                    .inner()
                    .try_wait()
                    .map_err(|e| e.to_string())?
                    .is_none()
                {
                    return Err(error.to_string());
                }
            }
            let _ = child.wait();
        }
        Ok(())
    }
}

pub struct Session {
    run_id: u64,
    workspace_id: Option<u64>,
    status: Status,
    plan: Option<Plan>,
    execution: Option<Execution>,
    logs: Arc<Mutex<LogBuffer>>,
    failure: Option<String>,
    port_hint: Option<Address>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            run_id: 0,
            workspace_id: None,
            status: Status::Idle,
            plan: None,
            execution: None,
            logs: Arc::default(),
            failure: None,
            port_hint: None,
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(exec) = self.execution.take() {
            let _ = exec.stop();
        }
    }
}

#[derive(Default)]
pub struct Runner(Mutex<Session>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub run_id: u64,
    pub workspace_id: Option<u64>,
    pub status: Status,
    pub kind: Option<&'static str>,
    pub command: Option<String>,
    pub pid: Option<u32>,
    pub port: Option<u16>,
    pub preview_url: Option<String>,
    pub failure: Option<String>,
    pub suggested_file: Option<String>,
    pub log_revision: u64,
    pub logs: Vec<Log>,
}

fn pump(
    stream: Option<impl Read + Send + 'static>,
    logs: &Arc<Mutex<LogBuffer>>,
    label: &'static str,
) {
    let Some(mut stream) = stream else { return };
    let logs = Arc::clone(logs);
    thread::spawn(move || {
        let mut read_buffer = [0u8; 4096];
        let mut line = Vec::new();
        while let Ok(count) = stream.read(&mut read_buffer) {
            if count == 0 {
                break;
            }
            for &byte in &read_buffer[..count] {
                if byte == b'\n' || byte == b'\r' {
                    if let Ok(mut logs) = logs.lock() {
                        logs.add(label, &String::from_utf8_lossy(&line));
                    }
                    line.clear();
                } else if line.len() < MAX_LINE {
                    line.push(byte);
                }
            }
        }
        if !line.is_empty() {
            if let Ok(mut logs) = logs.lock() {
                logs.add(label, &String::from_utf8_lossy(&line));
            }
        }
    });
}

fn unbound_port_hint(root: &std::path::Path, plan: &Plan) -> Option<Address> {
    static PORT: OnceLock<Regex> = OnceLock::new();
    let entry = plan.entry.as_ref()?;
    let text = workspace::read(root, entry, 96 * 1024).ok()?;
    let port = PORT
        .get_or_init(|| Regex::new(r"(?:\.listen\(\s*|\bport\s*=\s*)([0-9]{1,5})\b").unwrap())
        .captures(&text)?[1]
        .parse()
        .ok()?;
    let address = Address::ipv4(port);
    (port > 0 && !address.ready()).then_some(address)
}

impl Session {
    fn note(&self, stream: &'static str, text: &str) {
        if let Ok(mut logs) = self.logs.lock() {
            logs.add(stream, text);
        }
    }

    fn fail(&mut self, error: String) {
        self.note("error", &error);
        self.status = Status::Failed;
        self.failure = Some(error);
    }

    fn update(&mut self) {
        if let Some(Execution::Child(child)) = self.execution.as_mut() {
            match child.inner().try_wait() {
                Ok(None) => (),
                Ok(Some(status)) => {
                    if let Some(exec) = self.execution.take() {
                        let _ = exec.stop();
                    }
                    if status.success() {
                        self.status = Status::Exited;
                        self.note("system", "Process finished successfully.");
                    } else {
                        self.fail(format!("Process exited with {status}."));
                    }
                }
                Err(err) => self.fail(format!("Could not check the process: {err}")),
            }
        }
    }

    fn launch(&mut self, root: &std::path::Path, plan: Plan) {
        self.note("system", &format!("Running {}", plan.command()));
        self.port_hint = unbound_port_hint(root, &plan);
        let result: Result<Execution, String> = match &plan.launch {
            Launch::Process { program, args } => Command::new(program)
                .args(args)
                .current_dir(root)
                .env("HOST", "127.0.0.1")
                .env("BROWSER", "none")
                .env("PYTHONUNBUFFERED", "1")
                .env("NO_COLOR", "1")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .group_spawn()
                .map(|mut child| {
                    pump(child.inner().stdout.take(), &self.logs, "stdout");
                    pump(child.inner().stderr.take(), &self.logs, "stderr");
                    Execution::Child(child)
                })
                .map_err(|err| format!("Could not start {program}: {err}")),
            Launch::Static { directory } => StaticServer::start(directory.clone()).map(|server| {
                self.note(
                    "system",
                    &format!("Serving {}", Address::ipv4(server.port).url()),
                );
                Execution::Static { _server: server }
            }),
        };
        self.plan = Some(plan);
        match result {
            Ok(exec) => {
                self.execution = Some(exec);
                self.status = Status::Running;
            }
            Err(error) => self.fail(error),
        }
    }

    fn stop(&mut self) -> Result<(), String> {
        if let Some(exec) = self.execution.take() {
            exec.stop()?;
            self.status = Status::Stopped;
            self.failure = None;
            self.note("system", "Process stopped.");
        }
        Ok(())
    }

    fn snapshot(&self) -> Snapshot {
        let logs = self
            .logs
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let address = logs
            .address
            .clone()
            .or_else(|| self.port_hint.clone().filter(Address::ready));
        let log_revision = logs.revision;
        let lines = logs.lines.iter().cloned().collect();
        let failure = self
            .failure
            .as_ref()
            .map(|error| match &logs.failure_detail {
                Some(detail) => format!("{error} {detail}"),
                None => error.clone(),
            });
        drop(logs);
        let preview = address
            .as_ref()
            .filter(|address| self.status == Status::Running && address.ready());
        Snapshot {
            run_id: self.run_id,
            workspace_id: self.workspace_id,
            status: self.status,
            kind: self.plan.as_ref().map(|p| p.kind),
            command: self.plan.as_ref().map(Plan::command),
            pid: match &self.execution {
                Some(Execution::Child(child)) => Some(child.id()),
                _ => None,
            },
            port: address.as_ref().map(|address| address.port),
            preview_url: preview.map(Address::url),
            failure,
            suggested_file: self.plan.as_ref().and_then(|p| p.entry.clone()),
            log_revision,
            logs: lines,
        }
    }
}

impl Runner {
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Session>, String> {
        self.0
            .lock()
            .map_err(|_| "Run Center is unavailable.".into())
    }

    pub fn start(&self, workspace: &Workspace, restart: bool) -> Result<Snapshot, String> {
        self.start_with(workspace, restart, || project::detect(&workspace.root))
    }

    pub fn start_plan(&self, workspace: &Workspace, plan: Plan) -> Result<Snapshot, String> {
        self.start_with(workspace, false, || Ok(plan))
    }

    fn start_with(
        &self,
        workspace: &Workspace,
        restart: bool,
        plan: impl FnOnce() -> Result<Plan, String>,
    ) -> Result<Snapshot, String> {
        let mut session = self.lock()?;
        session.update();
        if session.execution.is_some() && !restart {
            return Err("A project is running. Stop it or choose Restart.".into());
        }
        session.stop()?;
        let mut next = Session::default();
        next.run_id = session.run_id + 1;
        next.workspace_id = Some(workspace.id);
        *session = next;
        match plan() {
            Ok(plan) => session.launch(&workspace.root, plan),
            Err(err) => session.fail(err),
        }
        Ok(session.snapshot())
    }

    pub fn snapshot(&self) -> Result<Snapshot, String> {
        let mut session = self.lock()?;
        session.update();
        Ok(session.snapshot())
    }

    pub fn stop(&self) -> Result<Snapshot, String> {
        let mut session = self.lock()?;
        session.stop()?;
        Ok(session.snapshot())
    }

    pub fn clear(&self) -> Result<Snapshot, String> {
        let session = self.lock()?;
        if let Ok(mut logs) = session.logs.lock() {
            logs.lines.clear();
            logs.bytes = 0;
            logs.revision += 1;
        }
        Ok(session.snapshot())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn reads_only_loopback_run_addresses() {
        assert_eq!(
            address_in("Local: http://localhost:5173/").unwrap().url(),
            "http://127.0.0.1:5173/"
        );
        assert_eq!(
            address_in("Uvicorn running on http://0.0.0.0:8000")
                .unwrap()
                .port,
            8000
        );
        assert_eq!(
            address_in("Server listening on port 3000").unwrap().port,
            3000
        );
        assert!(address_in("Open https://example.test:4444/").is_none());
        assert!(address_in("http://127.0.0.1:70000/").is_none());
        assert!(address_in("http://127.0.0.1:8080123/").is_none());
    }

    #[test]
    fn static_preview_tracks_start_stop_and_restart() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::write(root.join("index.html"), "hello").unwrap();
        let workspace = Workspace { id: 1, root };
        let runner = Runner::default();
        let first = runner.start(&workspace, false).unwrap();
        assert_eq!(first.status, Status::Running);
        assert!(first.preview_url.is_some());
        assert!(runner.start(&workspace, false).is_err());
        let second = runner.start(&workspace, true).unwrap();
        assert_ne!(first.run_id, second.run_id);
        assert!(runner.clear().unwrap().logs.is_empty());
        let stopped = runner.stop().unwrap();
        assert_eq!(stopped.status, Status::Stopped);
        assert!(stopped.preview_url.is_none());
        // tiny_http closes its listening socket on its accept thread.
        let port = second.port.unwrap();
        let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        while TcpStream::connect_timeout(&address, std::time::Duration::from_millis(100)).is_ok() {
            assert!(std::time::Instant::now() < deadline, "Preview kept port {port} open");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn recent_crash_diagnostic_is_visible_above_the_stack_and_survives_clear() {
        let mut session = Session::default();
        session.note("stderr", "TypeError: broken handler");
        session.note("stderr", "    at main (server.js:4:7)");
        session.fail("Process exited with exit status: 1.".into());
        let runner = Runner(Mutex::new(session));
        let cleared = runner.clear().unwrap();
        assert!(cleared.logs.is_empty());
        assert_eq!(
            cleared.failure.as_deref(),
            Some("Process exited with exit status: 1. TypeError: broken handler")
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn stops_the_process_and_its_worker_children() {
        let temp = tempfile::tempdir().unwrap();
        let mut session = Session::default();
        session.launch(
            temp.path(),
            Plan {
                kind: "Fixture",
                entry: None,
                launch: Launch::Process {
                    program: "sh".into(),
                    args: vec!["-c".into(), "sleep 25 & echo worker:$!; wait".into()],
                },
            },
        );
        let mut pid = None;
        for _ in 0..100 {
            pid = session.snapshot().logs.iter().find_map(|log| {
                log.text
                    .strip_prefix("worker:")
                    .and_then(|p| p.parse::<u32>().ok())
            });
            if pid.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let pid = pid.expect("a real child process was started");
        assert!(std::path::Path::new(&format!("/proc/{pid}")).exists());
        session.stop().unwrap();
        for _ in 0..100 {
            let stat = fs::read_to_string(format!("/proc/{pid}/stat"));
            if stat.is_err()
                || stat
                    .unwrap()
                    .rsplit_once(") ")
                    .is_some_and(|(_, fields)| fields.starts_with(['Z', 'X']))
            {
                assert_eq!(session.status, Status::Stopped);
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("A worker child survived Stop");
    }
}
