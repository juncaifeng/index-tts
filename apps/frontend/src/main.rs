#![forbid(unsafe_code)]
// 发布版不带控制台窗口：这是桌面应用，不是终端程序。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use rune::tok::{self, Family};

#[cfg(windows)]
use std::os::windows::process::CommandExt;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
use rune::{App, AppSpec, Color, Cx, El, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};

mod daemon;
use daemon::Daemon;

const DEFAULT_PORT: u16 = 17860;
const CJK: &str = "Microsoft YaHei, Noto Sans CJK SC";

fn cjk(style: rune::TextStyle) -> rune::TextStyle {
    style.family(Family::Named(CJK))
}

struct State {
    daemon: Daemon,
    /// python-build-standalone interpreter inside the backend package.
    backend_python: String,
    /// model package directory passed to the daemon as --model-dir.
    model_dir: String,
    port: u16,
    note: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            daemon: Daemon { port: DEFAULT_PORT, ..Default::default() },
            backend_python: default_backend_python(),
            model_dir: default_model_dir(),
            port: DEFAULT_PORT,
            note: String::new(),
        }
    }
}

fn exe_dir() -> std::path::PathBuf {
    std::env::current_exe().ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

fn default_backend_python() -> String {
    if let Ok(p) = std::env::var("INDEXTTS_BACKEND_RUNNER").or_else(|_| std::env::var("INDEXTTS_BACKEND_PYTHON")) { return p; }
    let script = exe_dir().join("backend").join("run.ps1");
    if script.exists() { return script.to_string_lossy().into_owned(); }
    let p = exe_dir().join("backend").join("python").join("Scripts").join("python.exe");
    if p.exists() { return p.to_string_lossy().into_owned(); }
    if cfg!(windows) { "backend\\run.ps1".into() } else { "backend/python/bin/python3".into() }
}

fn default_model_dir() -> String {
    if let Ok(p) = std::env::var("INDEXTTS_MODEL_DIR") { return p; }
    if cfg!(windows) {
        let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into());
        std::path::Path::new(&base).join("IndexTTS").join("models").join("IndexTTS-2.5").to_string_lossy().into_owned()
    } else {
        "model".into()
    }
}

fn spawn_update() {
    // update.ps1 查询 GitHub latest release，下载最新安装器并运行。
    let script = exe_dir().join("update.ps1");
    if !script.exists() { return; }
    let mut cmd = std::process::Command::new("powershell");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File"]).arg(script);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let _ = cmd.spawn();
}

fn open_model_dir(dir: &str) {
    let _ = std::process::Command::new("explorer").arg(dir).spawn();
}

fn init() -> State { State::default() }

fn button(label: &str, fg: Color) -> El {
    rune::el()
        .role("button")
        .label(label)
        .focusable(true)
        .px(10.0)
        .py(6.0)
        .radius(6.0)
        .child(rune::text(label).font(cjk(tok::type_::BODY)).color(fg))
}

fn view(s: &State, _cx: &mut Cx<State>) -> El {
    let t = tok::theme(true);
    let port = s.port;

    let header = rune::text("IndexTTS · Daemon")
        .font(cjk(tok::type_::TITLE))
        .color(t.text);

    let start = button("启动 daemon", t.text).on_press(|s: &mut State| {
        let py = s.backend_python.clone();
        let model_dir = s.model_dir.clone();
        s.daemon.start(&py, &model_dir, s.port);
    });
    let stop = button("停止", t.text).on_press(|s: &mut State| s.daemon.stop());
    let restart = button("重启", t.text).on_press(move |s: &mut State| {
        let py = s.backend_python.clone();
        let model_dir = s.model_dir.clone();
        s.daemon.restart(&py, &model_dir, port);
    });
    let refresh = button("刷新", t.text).on_press(|_s: &mut State| {});
    let update = button("检查更新", t.text).on_press(|_s: &mut State| spawn_update());
    let open_dir = button("模型目录", t.text).on_press(|s: &mut State| open_model_dir(&s.model_dir));

    let controls = rune::el().gap(8.0)
        .child(start).child(stop).child(restart).child(refresh)
        .child(update).child(open_dir);

    // 根容器填满窗口 + 不透明背景；文本显式着色 + CJK family，避免"黑窗口/方框"。
    rune::col()
        .w_full()
        .h_full()
        .padding(16.0)
        .gap(8.0)
        .fill(t.bg)
        .child(header)
        .child(controls)
        .child(rune::text(format!("状态: {}", s.daemon.status_str())).font(cjk(tok::type_::BODY)).color(t.text))
        .child(rune::text(format!("endpoint: {}", s.daemon.endpoint())).font(cjk(tok::type_::BODY)).color(t.text_secondary))
        .child(rune::text(format!("模型包: {}", s.model_dir)).font(cjk(tok::type_::BODY)).color(t.text_secondary))
        .child(rune::text(format!("后端启动器: {}", s.backend_python)).font(cjk(tok::type_::BODY)).color(t.text_secondary))
        .child(rune::text(s.note.clone()).font(cjk(tok::type_::BODY)).color(t.text_secondary))
        .child(rune::text("—— daemon 日志 ——").font(cjk(tok::type_::BODY)).color(t.text))
        .child(rune::text(s.daemon.logs()).font(cjk(tok::type_::BODY)).color(t.text_secondary))
}

fn main() {
    let mut spec = AppSpec::new("IndexTTS", (900.0, 640.0), init, view);
    spec.min_size = Some((640.0, 420.0));

    let app = App::new(spec);
    let handle_show = app.handle();
    let handle_quit = app.handle();

    // 系统托盘 + 后台运行。Windows 支持；不支持的平台静默跳过。
    let icon = TrayIcon::rgba(1, 1, vec![0x1e, 0x88, 0xe5, 0xff]);
    let tray_spec = TraySpec::new("com.indextts.app", "IndexTTS", icon)
        .tooltip("IndexTTS")
        .menu(vec![
            TrayItem::action("open", "打开"),
            TrayItem::Separator,
            TrayItem::action("quit", "退出"),
        ]);
    let _tray = Tray::new(tray_spec, move |event| match event {
        TrayEvent::Activate { .. } => handle_show.show(),
        TrayEvent::Menu(id) => {
            if id == "open" { handle_show.show(); }
            else if id == "quit" { handle_quit.quit(); }
        }
        _ => {}
    }).ok();

    // keep_running: 关闭窗口不退出，留在托盘后台；由托盘"退出"结束。
    app.keep_running().run();
}
