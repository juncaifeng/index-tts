use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MAX_LOG_BYTES: u64 = 16 * 1024 * 1024;
const TAIL_BYTES: u64 = 512 * 1024;
const MAX_LOG_LINES: usize = 600;
const MAX_LINE_CHARS: usize = 1500;

/// Lifecycle + status of the IndexTTS backend daemon (sidecar process).
#[derive(Default)]
pub struct Daemon {
    pub child: Option<Child>,
    pub status: Status,
    pub port: u16,
    pub last_error: Option<String>,
    pub log_path: Option<PathBuf>,
}

#[derive(Default, PartialEq, Clone, Copy, Debug)]
pub enum Status {
    #[default]
    Stopped,
    Starting,
    Running,
    Error,
}

impl Daemon {
    /// Whether the child process is alive; reaps it if it exited.
    pub fn is_running(&mut self) -> bool {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(Some(_status)) => {
                    self.child = None;
                    self.status = Status::Stopped;
                    false
                }
                Ok(None) => true,
                Err(e) => {
                    self.last_error = Some(format!("try_wait failed: {e}"));
                    false
                }
            }
        } else {
            false
        }
    }

    /// Start the backend service. `runner` is either `backend\\run.ps1` (bootstrap +
    /// daemon) or a python interpreter. No console window is created.
    pub fn start(&mut self, runner: &str, model_dir: &str, port: u16) {
        if self.is_running() {
            return;
        }
        self.port = port;
        self.last_error = None;
        self.status = Status::Starting;

        let log_path = std::env::temp_dir().join("indextts-daemon.log");
        // A long generation writes tqdm progress with huge space-padded erase lines.
        // Rotate before it grows without bound; logs() reads only a clean tail anyway.
        if std::fs::metadata(&log_path).map(|m| m.len() > MAX_LOG_BYTES).unwrap_or(false) {
            let _ = std::fs::remove_file(&log_path);
        }
        let log_file = std::fs::File::create(&log_path).ok();
        let err_file = log_file.as_ref().and_then(|f| f.try_clone().ok());

        let port_str = port.to_string();
        let mut cmd = if runner.to_ascii_lowercase().ends_with(".ps1") {
            let mut c = Command::new("powershell");
            c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File", runner]);
            c
        } else {
            let mut c = Command::new(runner);
            c.arg("-m").arg("indextts.daemon");
            c
        };
        cmd.arg("--host").arg("127.0.0.1")
            .arg("--port").arg(&port_str)
            .arg("--model-dir").arg(model_dir)
            .arg("--auto-download");
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.stdout(match log_file { Some(f) => Stdio::from(f), None => Stdio::null() });
        cmd.stderr(match err_file { Some(f) => Stdio::from(f), None => Stdio::null() });

        match cmd.spawn() {
            Ok(child) => {
                self.child = Some(child);
                self.log_path = Some(log_path);
                self.status = Status::Running;
            }
            Err(e) => {
                self.status = Status::Error;
                self.last_error = Some(format!("spawn failed: {e}"));
            }
        }
    }

    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.status = Status::Stopped;
    }

    pub fn restart(&mut self, python: &str, model_dir: &str, port: u16) {
        self.stop();
        self.start(python, model_dir, port);
    }

    pub fn endpoint(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn log_path_string(&self) -> String {
        self.log_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    }

    /// Clean tail of the captured daemon log: last 512 KiB, progress-bar erase
    /// runs and whitespace-only segments removed, at most 600 lines.
    pub fn logs(&self) -> String {
        let Some(path) = &self.log_path else { return String::new(); };
        let Ok(mut f) = std::fs::File::open(path) else { return String::new(); };
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        if len > TAIL_BYTES {
            let _ = f.seek(SeekFrom::Start(len - TAIL_BYTES));
        }
        let mut buf = Vec::new();
        let _ = f.read_to_end(&mut buf);
        sanitize_log(&String::from_utf8_lossy(&buf))
    }
}

impl Daemon {
    pub fn status_str(&self) -> String {
        match self.status {
            Status::Stopped => "已停止".into(),
            Status::Starting => "启动中".into(),
            Status::Running => "运行中".into(),
            Status::Error => "出错".into(),
        }
    }
}

/// Drop ANSI escapes, split on CR/LF (tqdm redraws with \r and pads with spaces),
/// keep non-empty lines, cap line length, and return the last MAX_LOG_LINES.
fn sanitize_log(raw: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for segment in raw.split(|c| c == '\n' || c == '\r') {
        let clean = strip_ansi(segment);
        let line = clean.trim();
        if line.is_empty() {
            continue;
        }
        let count = line.chars().count();
        if count > MAX_LINE_CHARS {
            let mut clipped: String = line.chars().take(MAX_LINE_CHARS).collect();
            clipped.push_str(" …(truncated)");
            out.push(clipped);
        } else {
            out.push(line.to_string());
        }
    }
    let start = out.len().saturating_sub(MAX_LOG_LINES);
    out[start..].join("\n")
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if matches!(chars.peek(), Some('[')) {
                chars.next();
                while let Some(n) = chars.next() {
                    if ('@'..='~').contains(&n) {
                        break;
                    }
                }
            } else {
                let _ = chars.next();
            }
        } else {
            out.push(c);
        }
    }
    out
}
