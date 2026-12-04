use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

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

    pub fn status_label(&mut self) -> String {
        if self.is_running() {
            self.status = Status::Running;
        }
        match self.status {
            Status::Stopped => "已停止".into(),
            Status::Starting => "启动中".into(),
            Status::Running => "运行中".into(),
            Status::Error => "出错".into(),
        }
    }

    pub fn endpoint(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Tail of the captured daemon log (last ~4000 bytes).
    pub fn logs(&self) -> String {
        let Some(path) = &self.log_path else { return String::new(); };
        let Ok(mut f) = std::fs::File::open(path) else { return String::new(); };
        let mut buf = Vec::new();
        let _ = f.read_to_end(&mut buf);
        let start = buf.len().saturating_sub(4000);
        String::from_utf8_lossy(&buf[start..]).into_owned()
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
    pub fn clone_status(&self) -> Status { self.status }
}
