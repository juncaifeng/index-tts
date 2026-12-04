use rune::{App, AppSpec, Cx, El, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};

mod daemon;
use daemon::Daemon;

const DEFAULT_PORT: u16 = 17860;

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

fn default_backend_python() -> String {
    // In the packaged app the backend package lives next to the frontend.
    // Override at runtime via INDEXTTS_BACKEND_PYTHON.
    std::env::var("INDEXTTS_BACKEND_PYTHON").unwrap_or_else(|_| {
        if cfg!(windows) { "backend\\python\\python.exe".into() } else { "backend/python/bin/python3".into() }
    })
}

fn default_model_dir() -> String {
    std::env::var("INDEXTTS_MODEL_DIR").unwrap_or_else(|_| "model".into())
}

fn init() -> State { State::default() }

fn button(label: &str) -> El {
    rune::el().role("button").label(label).child(rune::text(label)).focusable(true)
}

fn view(s: &State, _cx: &mut Cx<State>) -> El {
    let port = s.port;

    let header = rune::text("IndexTTS · Daemon");

    let start = button("启动 daemon").on_press(|s: &mut State| {
        let py = s.backend_python.clone();
        let model_dir = s.model_dir.clone();
        s.daemon.start(&py, &model_dir, s.port);
    });
    let stop = button("停止").on_press(|s: &mut State| s.daemon.stop());
    let restart = button("重启").on_press(move |s: &mut State| {
        let py = s.backend_python.clone();
        let model_dir = s.model_dir.clone();
        s.daemon.restart(&py, &model_dir, port);
    });
    let refresh = button("刷新").on_press(|_s: &mut State| {});

    let controls = rune::el().child(start).child(stop).child(restart).child(refresh);

    rune::col()
        .w_full().h_full()
        .gap(8.0)
        .child(header)
        .child(controls)
        .child(rune::text(format!("状态: {}", s.daemon.status_str())))
        .child(rune::text(format!("endpoint: {}", s.daemon.endpoint())))
        .child(rune::text(format!("模型包: {}", s.model_dir)))
        .child(rune::text(format!("后端 Python: {}", s.backend_python)))
        .child(rune::text(s.note.clone()))
        .child(rune::text("—— daemon 日志 ——"))
        .child(rune::text(s.daemon.logs()))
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
