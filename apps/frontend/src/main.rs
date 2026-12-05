#![forbid(unsafe_code)]
// 发布版不带控制台窗口：这是桌面应用，不是终端程序。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::cell::Cell;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::rc::Rc;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rune::tok::{self, Family};
use rune::{
    App, AppSpec, Color, Cx, El, Latest, Player, ScrollSource, TextEdit, TextStyle, Tray,
    TrayEvent, TrayIcon, TrayItem, TraySpec, text_input,
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

mod daemon;
use daemon::Daemon;

const DEFAULT_PORT: u16 = 17860;
const CJK: &str = "Microsoft YaHei, Noto Sans CJK SC";
const LANGS: &[(&str, &str)] = &[("ZH", "中文"), ("EN", "英文"), ("JA", "日文"), ("ES", "西语"), ("AR", "阿语")];

fn cjk(style: TextStyle) -> TextStyle {
    style.family(Family::Named(CJK))
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Synth,
    Daemon,
}

struct State {
    tab: Tab,
    text: TextEdit,
    ref_audio: Option<PathBuf>,
    lang: &'static str,
    out_path: String,
    message: String,
    generating: bool,
    job: Latest<Result<String, String>>,
    playback: Option<Player>,
    // daemon
    daemon: Daemon,
    backend_python: String,
    model_dir: String,
    port: u16,
    note: String,
    log_follow: bool,
    /// Set by the log viewport when the user scrolls it directly; poll turns follow off.
    follow_break: Rc<Cell<bool>>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            tab: Tab::Synth,
            text: TextEdit::new("你好，欢迎使用 IndexTTS。这是一段用于测试语音合成的示例文本。"),
            ref_audio: None,
            lang: "ZH",
            out_path: String::new(),
            message: String::new(),
            generating: false,
            job: Latest::default(),
            playback: None,
            daemon: Daemon { port: DEFAULT_PORT, ..Default::default() },
            backend_python: default_backend_python(),
            model_dir: default_model_dir(),
            port: DEFAULT_PORT,
            note: String::new(),
            log_follow: true,
            follow_break: Rc::new(Cell::new(false)),
        }
    }
}

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn default_backend_python() -> String {
    if let Ok(p) = std::env::var("INDEXTTS_BACKEND_RUNNER").or_else(|_| std::env::var("INDEXTTS_BACKEND_PYTHON")) {
        return p;
    }
    let script = exe_dir().join("backend").join("run.ps1");
    if script.exists() {
        return script.to_string_lossy().into_owned();
    }
    let p = exe_dir().join("backend").join("python").join("Scripts").join("python.exe");
    if p.exists() {
        return p.to_string_lossy().into_owned();
    }
    if cfg!(windows) { "backend\\run.ps1".into() } else { "backend/python/bin/python3".into() }
}

fn default_model_dir() -> String {
    if let Ok(p) = std::env::var("INDEXTTS_MODEL_DIR") {
        return p;
    }
    // 安装目录旁的 model/（用户在 E: 等大分区安装时优先），避免塞满 C:。
    let local = exe_dir().join("model");
    if local.exists() {
        return local.to_string_lossy().into_owned();
    }
    if cfg!(windows) {
        let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into());
        std::path::Path::new(&base)
            .join("IndexTTS")
            .join("models")
            .join("IndexTTS-2.5")
            .to_string_lossy()
            .into_owned()
    } else {
        "model".into()
    }
}

fn unique_out() -> PathBuf {
    let n = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    std::env::temp_dir().join(format!("indextts-{n}.wav"))
}

/// 阻塞 HTTP POST（本地 daemon，纯 HTTP，无需 TLS）。由 Latest 的工作线程调用。
fn http_post(port: u16, path: &str, body: &str) -> Result<String, String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .map_err(|e| format!("无法连接后端 127.0.0.1:{}（请先启动 daemon）: {}", port, e))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1800)));
    let req = format!(
        "POST {} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        path,
        body.as_bytes().len(),
        body
    );
    stream.write_all(req.as_bytes()).map_err(|e| format!("发送请求失败: {e}"))?;
    let mut resp = String::new();
    stream.read_to_string(&mut resp).map_err(|e| format!("读取响应失败: {e}"))?;
    let status = resp.lines().next().unwrap_or("").to_string();
    let payload = resp.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    if !status.contains(" 200") && !status.contains(" 202") {
        return Err(if payload.is_empty() { status } else { payload });
    }
    Ok(payload)
}

fn synth(port: u16, body: &str) -> Result<String, String> {
    let payload = http_post(port, "/synthesize", body)?;
    let value: serde_json::Value = serde_json::from_str(&payload).map_err(|e| format!("bad json: {e}: {payload}"))?;
    if let Some(p) = value.get("output_path").and_then(|v| v.as_str()) {
        return Ok(p.to_string());
    }
    if let Some(e) = value.get("error").and_then(|v| v.as_str()) {
        return Err(e.to_string());
    }
    Err(payload)
}

fn spawn_update() {
    let script = exe_dir().join("update.ps1");
    if !script.exists() {
        return;
    }
    let mut cmd = std::process::Command::new("powershell");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File"])
        .arg(script);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let _ = cmd.spawn();
}

fn reveal_file(path: &str) {
    if path.is_empty() {
        return;
    }
    let _ = std::process::Command::new("explorer")
        .arg(format!("/select,{path}"))
        .spawn();
}

fn open_model_dir(dir: &str) {
    let _ = std::process::Command::new("explorer").arg(dir).spawn();
}

fn button(label: &str, fg: Color, bg: Color) -> El {
    rune::el()
        .role("button")
        .label(label)
        .focusable(true)
        .px(10.0)
        .py(6.0)
        .radius(6.0)
        .fill(bg)
        .child(rune::text(label).font(cjk(tok::type_::BODY)).color(fg))
}

fn copy_text(text: &str) {
    let mut cmd = std::process::Command::new("powershell");
    cmd.args([
        "-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden",
        "-Command", "$t=[Console]::In.ReadToEnd(); Set-Clipboard -Value $t",
    ]);
    cmd.stdin(std::process::Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    if let Ok(mut child) = cmd.spawn() {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let _ = child.wait();
    }
}

fn is_headless() -> bool {
    std::env::args().skip(1).any(|a| {
        a == "--snap" || a == "--tree" || a == "--list-scenes" || a == "--list-windows"
            || a == "--script" || a == "--trace" || a == "--strip" || a == "--video" || a == "--html"
            || a.starts_with("--snap=")
    })
}

fn init() -> State {
    State::default()
}

fn view(s: &State, _cx: &mut Cx<State>) -> El {
    let t = tok::theme(true);

    let max = cjk(tok::type_::TITLE);
    let body = cjk(tok::type_::BODY);

    let tab_synth = button("语音合成", if s.tab == Tab::Synth { Color::WHITE } else { t.text },
        if s.tab == Tab::Synth { tok::accent(0, true) } else { t.card })
        .on_press(|s: &mut State| s.tab = Tab::Synth);
    let tab_daemon = button("Daemon", if s.tab == Tab::Daemon { Color::WHITE } else { t.text },
        if s.tab == Tab::Daemon { tok::accent(0, true) } else { t.card })
        .on_press(|s: &mut State| s.tab = Tab::Daemon);

    let header = rune::el()
        .w_full()
        .gap(10.0)
        .child(rune::text("IndexTTS").font(max).color(t.text))
        .child(tab_synth)
        .child(tab_daemon);

    let content = match s.tab {
        Tab::Synth => synth_view(s, &t, body),
        Tab::Daemon => daemon_view(s, &t, body),
    };

    rune::col()
        .w_full()
        .h_full()
        .padding(16.0)
        .gap(12.0)
        .fill(t.bg)
        .child(header)
        .child(content)
}

fn synth_view(s: &State, t: &tok::Theme, body: TextStyle) -> El {
    let ref_text = match &s.ref_audio {
        Some(p) => format!("参考音频: {}", p.display()),
        None => "参考音频: （未选择）".to_string(),
    };
    let choose = button("选择参考音频…", t.text, t.card).on_press(|s: &mut State| {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("音频", &["wav", "mp3", "flac", "m4a", "ogg"])
            .pick_file()
        {
            s.ref_audio = Some(path);
        }
    });

    let mut lang_row = rune::el().gap(6.0);
    for &(code, label) in LANGS {
        let active = s.lang == code;
        let pill = button(label, if active { Color::WHITE } else { t.text },
            if active { tok::accent(0, true) } else { t.card })
            .on_press(move |s: &mut State| s.lang = code);
        lang_row = lang_row.child(pill);
    }

    let play = button("播放", t.text, t.card).on_press(|s: &mut State| {
        if !s.out_path.is_empty() && std::path::Path::new(&s.out_path).exists() {
            let player = Player::audio(PathBuf::from(&s.out_path));
            player.play();
            s.playback = Some(player);
        }
    });

    let generate_label = if s.generating { "生成中…" } else { "生成语音" };
    let generate = button(generate_label, Color::WHITE, tok::accent(0, true)).on_press(|s: &mut State| {
        if s.generating {
            return;
        }
        let text = s.text.text.trim().to_string();
        if text.is_empty() {
            s.message = "请先输入要合成的文本".into();
            return;
        }
        let Some(ref_audio) = s.ref_audio.clone() else {
            s.message = "请先选择参考音频（voice prompt）".into();
            return;
        };
        let out = unique_out();
        s.out_path = out.to_string_lossy().into_owned();
        let payload = serde_json::json!({
            "text": text,
            "spk_audio_prompt": ref_audio.to_string_lossy().to_string(),
            "lang": s.lang,
            "output_path": s.out_path,
            "duration_factor": 1.0,
            "verbose": false
        });
        s.message = "生成中…（首次可能要加载模型/下载模型，请稍候）".into();
        s.generating = true;
        let port = s.port;
        let body = payload.to_string();
        s.job.request((port, body), |(port, body)| synth(port, &body));
    });

    rune::col()
        .w_full()
        .gap(10.0)
        .child(rune::text("文本").font(body).color(t.text_secondary))
        .child(
            text_input(&s.text, body)
                .key("text")
                .w_full()
                .h(180.0)
                .padding(10.0)
                .fill(t.card)
                .label("要合成的文本")
                .on_edit(|s: &mut State| &mut s.text),
        )
        .child(rune::text(ref_text).font(body).color(t.text))
        .child(choose)
        .child(rune::text("语言").font(body).color(t.text_secondary))
        .child(lang_row)
        .child(rune::text(format!("输出: {}", if s.out_path.is_empty() { "（尚未生成）" } else { &s.out_path })).font(body).color(t.text_secondary))
        .child(rune::el().gap(10.0).child(generate).child(play))
        .child(rune::text(s.message.clone()).font(body).color(t.text))
}

fn daemon_view(s: &State, t: &tok::Theme, body: TextStyle) -> El {
    let start = button("启动 daemon", t.text, t.card).on_press(|s: &mut State| {
        let py = s.backend_python.clone();
        let model_dir = s.model_dir.clone();
        s.daemon.start(&py, &model_dir, s.port);
    });
    let stop = button("停止", t.text, t.card).on_press(|s: &mut State| s.daemon.stop());
    let restart = button("重启", t.text, t.card).on_press(|s: &mut State| {
        let py = s.backend_python.clone();
        let model_dir = s.model_dir.clone();
        let port = s.port;
        s.daemon.restart(&py, &model_dir, port);
    });
    let refresh = button("刷新", t.text, t.card).on_press(|_s: &mut State| {});
    let update = button("检查更新", t.text, t.card).on_press(|_s: &mut State| spawn_update());
    let open_dir = button("模型目录", t.text, t.card).on_press(|s: &mut State| open_model_dir(&s.model_dir));

    rune::col()
        .w_full()
        .gap(8.0)
        .child(rune::el().gap(8.0).child(start).child(stop).child(restart).child(refresh).child(update).child(open_dir))
        .child(rune::text(format!("状态: {}", s.daemon.status_str())).font(body).color(t.text))
        .child(rune::text(format!("endpoint: {}", s.daemon.endpoint())).font(body).color(t.text_secondary))
        .child(rune::text(format!("模型包: {}", s.model_dir)).font(body).color(t.text_secondary))
        .child(rune::text("—— daemon 日志 ——").font(body).color(t.text))
        .child({
            let follow_label = if s.log_follow { "自动跟随: 开" } else { "自动跟随: 关" };
            let follow = button(follow_label, t.text, t.card)
                .on_press(|s: &mut State| s.log_follow = !s.log_follow);
            let bottom = button("到底部", t.text, t.card)
                .on_press_tx(|s: &mut State, tx: &mut rune::Tx| {
                    s.log_follow = true;
                    tx.scroll_to_bottom_instant("log");
                });
            let page_up = button("上翻一页", t.text, t.card)
                .on_press_tx(|s: &mut State, tx: &mut rune::Tx| {
                    s.log_follow = false;
                    tx.scroll_page("log", -1);
                });
            let page_down = button("下翻一页", t.text, t.card)
                .on_press_tx(|s: &mut State, tx: &mut rune::Tx| {
                    s.log_follow = false;
                    tx.scroll_page("log", 1);
                });
            let copy_all = button("复制全部", t.text, t.card)
                .on_press(|s: &mut State| copy_text(&s.daemon.logs()));
            let copy_tail = button("复制最后100行", t.text, t.card).on_press(|s: &mut State| {
                let log = s.daemon.logs();
                let lines: Vec<&str> = log.lines().collect();
                let start = lines.len().saturating_sub(100);
                copy_text(&lines[start..].join("\n"));
            });
            let copy_errors = button("复制错误行", t.text, t.card).on_press(|s: &mut State| {
                let log = s.daemon.logs();
                let picked: Vec<&str> = log
                    .lines()
                    .filter(|l| {
                        let low = l.to_ascii_lowercase();
                        low.contains("error")
                            || low.contains("failed")
                            || low.contains("traceback")
                            || low.contains("exception")
                            || l.contains("失败")
                    })
                    .collect();
                let text = if picked.is_empty() {
                    "（日志里没有错误行）".to_string()
                } else {
                    picked.join("\n")
                };
                copy_text(&text);
            });
            let open_log = button("打开日志文件", t.text, t.card).on_press(|s: &mut State| {
                reveal_file(&s.daemon.log_path_string());
            });
            let refresh = button("刷新", t.text, t.card)
                .on_press_tx(|_s: &mut State, tx: &mut rune::Tx| tx.instant());
            rune::el()
                .gap(8.0)
                .child(follow)
                .child(bottom)
                .child(page_up)
                .child(page_down)
                .child(copy_all)
                .child(copy_tail)
                .child(copy_errors)
                .child(open_log)
                .child(refresh)
        })
        .child(
            rune::text("显示最后 600 行；进度条回车与空白已清理。可选中后 Ctrl+C，或点上方复制。")
                .font(body)
                .color(t.text_secondary),
        )
        .child(
            rune::el()
                .key("log")
                .scroll(if s.log_follow {
                    rune::ScrollSpec::stick_bottom()
                } else {
                    rune::ScrollSpec::default()
                })
                .on_scroll_offset({
                    let flag = s.follow_break.clone();
                    move |pos: rune::ScrollPos| {
                        if pos.source == ScrollSource::Direct {
                            flag.set(true);
                        }
                    }
                })
                .w_full()
                .h(340.0)
                .fill(t.card)
                .padding(8.0)
                .scroll_edge_fade(12.0)
                .child(
                    rune::text(s.daemon.logs())
                        .font(TextStyle::new(12.0, 400.0).family(Family::Named(
                            "Cascadia Mono, Consolas, Microsoft YaHei",
                        )))
                        .color(t.text_secondary)
                        .selectable(true)
                        .w_full(),
                ),
        )
}

fn main() {
    let mut spec = AppSpec::new("IndexTTS", (960.0, 720.0), init, view);
    spec.min_size = Some((680.0, 520.0));
    spec.setup = Some(|s: &mut State, waker| {
        s.job.set_waker(waker);
        // 启动即拉起后端 daemon（headless 截图/CI 时不启动，避免误装依赖）。
        if !is_headless() {
            let py = s.backend_python.clone();
            let md = s.model_dir.clone();
            s.daemon.start(&py, &md, s.port);
        }
    });
    spec.poll = Some(|s: &mut State, _t: f64, tx: &mut rune::Tx| {
        let mut changed = false;
        if let Some(result) = s.job.take() {
        s.generating = false;
        match result {
            Ok(path) => {
                s.out_path = path.clone();
                s.message = format!("完成: {path}");
            }
            Err(e) => s.message = format!("失败: {e}"),
        }
        tx.instant();
        changed = true;
        }
        if s.follow_break.take() {
            s.log_follow = false;
            changed = true;
        }
        if s.tab == Tab::Daemon {
            // Refresh the tail even with follow off, so copy/reading stays current.
            if s.log_follow {
                tx.scroll_to_bottom_instant("log");
            }
            tx.wake_after(Duration::from_millis(900));
            changed = true;
        }
        changed
    });

    let app = App::new(spec);
    let handle_show = app.handle();
    let handle_quit = app.handle();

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
    })
    .ok();

    app.keep_running().run();
}
