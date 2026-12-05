"""IndexTTS daemon: local HTTP service exposing the IndexTTS backend.

Sidecar process for the Rune desktop frontend. Stdlib-only HTTP server; the
model is loaded lazily so `--help` / `GET /health` work without torch,
GPU, or downloaded weights. Nothing runs at import time.
"""
from __future__ import annotations

import argparse
import json
import os
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

__all__ = ["main", "build_server", "model_status"]

_LOCK = threading.Lock()
_MODEL = None
_MODEL_DIR = None
_CFG_PATH = None
_MODEL_VERSION = "2.5"
_USE_QWEN_EMO = True

# 自动下载模型（安装后首次运行即可用，无需用户手动下载）。
_AUTO_DOWNLOAD = True
_DOWNLOAD_LOCK = threading.Lock()
_DOWNLOAD = {"state": "idle", "error": None}
MAIN_MODEL_REPO = "IndexTeam/IndexTTS-2.5"
# v2.5 的 config.yaml 把 emo_matrix/spk_matrix 映射到 feat2.pt/feat1.pt。
REQUIRED_MODEL_FILES = (
    "config.yaml", "gpt.pth", "s2mel.pth", "wav2vec2bert_stats.pt",
    "codec.pth", "feat1.pt", "feat2.pt",
    "multilingual_zh_ja_yue_char_del.tiktoken",
)
REQUIRED_MODEL_DIRS = ("qwen0.6bemo4-merge",)

DEFAULT_HOST = "127.0.0.1"
DEFAULT_PORT = 17860


def _default_model_dir() -> str:
    """用户可写数据目录；Program Files 不可写，模型绝不能放安装目录。"""
    env = os.environ.get("INDEXTTS_MODEL_DIR")
    if env:
        return env
    if os.name == "nt":
        base = os.environ.get("LOCALAPPDATA") or os.path.expanduser("~")
        return os.path.join(base, "IndexTTS", "models", "IndexTTS-2.5")
    base = os.environ.get("XDG_DATA_HOME") or os.path.expanduser("~/.local/share")
    return os.path.join(base, "indextts", "models", "IndexTTS-2.5")


def missing_model_files(model_dir=None) -> list:
    d = model_dir or _MODEL_DIR
    if not d:
        return ["<model-dir not set>"]
    missing = [f for f in REQUIRED_MODEL_FILES if not os.path.exists(os.path.join(d, f))]
    missing += [x + "/" for x in REQUIRED_MODEL_DIRS if not os.path.isdir(os.path.join(d, x))]
    return missing


def _download_worker():
    try:
        from indextts.utils.model_download import snapshot_download, ensure_models_available
        print("[indextts-daemon] downloading main model: " + MAIN_MODEL_REPO, flush=True)
        snapshot_download(MAIN_MODEL_REPO, local_dir=_MODEL_DIR)
        print("[indextts-daemon] downloading auxiliary models (hf_cache)", flush=True)
        ensure_models_available(_MODEL_DIR)
        with _DOWNLOAD_LOCK:
            _DOWNLOAD.update(state="done", error=None)
        print("[indextts-daemon] model download complete", flush=True)
    except Exception as e:
        with _DOWNLOAD_LOCK:
            _DOWNLOAD.update(state="error", error=str(e))
        print("[indextts-daemon] model download failed: " + str(e), file=sys.stderr, flush=True)


def start_model_download(force: bool = False) -> dict:
    missing = missing_model_files()
    if not missing and not force:
        with _DOWNLOAD_LOCK:
            _DOWNLOAD.update(state="done", error=None)
        return dict(_DOWNLOAD)
    with _DOWNLOAD_LOCK:
        if _DOWNLOAD.get("state") == "downloading":
            return dict(_DOWNLOAD)
        _DOWNLOAD.update(state="downloading", error=None)
    threading.Thread(target=_download_worker, name="indextts-model-download", daemon=True).start()
    return dict(_DOWNLOAD)


def model_status() -> dict:
    with _LOCK:
        loaded = _MODEL is not None
    try:
        import torch
        torch_available = True
        cuda = bool(torch.cuda.is_available())
        device = "cuda:0" if cuda else "cpu"
    except Exception:
        torch_available = False
        cuda = False
        device = None
    with _DOWNLOAD_LOCK:
        download = dict(_DOWNLOAD)
    return {
        "model_loaded": loaded,
        "model_dir": _MODEL_DIR,
        "model_version": _MODEL_VERSION,
        "torch_available": torch_available,
        "cuda_available": cuda,
        "device": device,
        "missing": missing_model_files(),
        "download": download,
    }


def _lazy_load_model():
    global _MODEL
    with _LOCK:
        if _MODEL is not None:
            return _MODEL
        if not _MODEL_DIR or not _CFG_PATH:
            raise RuntimeError("model not configured: set --model-dir / --cfg-path")
        if not os.path.isdir(_MODEL_DIR):
            raise RuntimeError("model directory not found: " + str(_MODEL_DIR))
        if not os.path.isfile(_CFG_PATH):
            missing = ", ".join(missing_model_files())
            raise RuntimeError(
                "model not downloaded yet (missing: " + missing + "); "
                "daemon auto-downloads on start, or POST /model/download"
            )
        try:
            from indextts.infer_v2_5 import IndexTTS2
        except Exception as e:
            raise RuntimeError("failed to import indextts.infer_v2_5: " + str(e)) from e
        # 没有 ninja + CUDA toolkit 时自定义 BigVGAN 内核必然回退；直接关掉以免刷 RuntimeError。
        # 需要时可用 INDEXTTS_USE_CUDA_KERNEL=1 打开。
        _MODEL = IndexTTS2(
            cfg_path=_CFG_PATH,
            model_dir=_MODEL_DIR,
            use_bf16=False,
            use_qwen_emo=_USE_QWEN_EMO,
            use_cuda_kernel=(os.environ.get("INDEXTTS_USE_CUDA_KERNEL") == "1"),
        )
        return _MODEL


def _unload_model():
    global _MODEL
    with _LOCK:
        _MODEL = None


def synthesize(payload: dict) -> dict:
    text = (payload.get("text") or "").strip()
    if not text:
        raise ValueError("'text' is required and must be non-empty")
    spk_audio_prompt = payload.get("spk_audio_prompt") or payload.get("spk_audio")
    if not spk_audio_prompt:
        raise ValueError("'spk_audio_prompt' is required (path to reference audio)")
    if not os.path.isfile(spk_audio_prompt):
        raise ValueError("reference audio not found: " + str(spk_audio_prompt))
    output_path = payload.get("output_path")
    if not output_path:
        raise ValueError("'output_path' is required")
    lang = payload.get("lang", "ZH")

    model = _lazy_load_model()
    kwargs = {}
    for key in (
        "emo_audio_prompt", "emo_alpha", "emo_vector", "use_emo_text", "emo_text",
        "use_random", "interval_silence", "max_text_tokens_per_segment",
        "duration_factor", "text_normalization",
    ):
        if key in payload:
            kwargs[key] = payload[key]

    result = model.infer(
        spk_audio_prompt=spk_audio_prompt,
        text=text,
        output_path=output_path,
        lang=lang,
        verbose=bool(payload.get("verbose", False)),
        **kwargs,
    )
    return {
        "output_path": output_path if os.path.isfile(output_path) else result,
        "sampling_rate": 22050,
        "lang": lang,
    }


class Handler(BaseHTTPRequestHandler):
    server_version = "IndexTTSDaemon/2.5"

    def _send_json(self, code, obj):
        body = json.dumps(obj, ensure_ascii=False).encode("utf-8")
        self.send_response(code)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def _read_json(self):
        length = int(self.headers.get("Content-Length") or 0)
        if length <= 0:
            return {}
        raw = self.rfile.read(length)
        return json.loads(raw.decode("utf-8"))

    def log_message(self, fmt, *args):
        sys.stderr.write("[indextts-daemon] " + (fmt % args) + chr(10))

    def do_GET(self):
        path = self.path.split("?", 1)[0].rstrip("/") or "/"
        if path in ("/health", "/", ""):
            self._send_json(200, dict({"status": "ok"}, **model_status()))
        elif path == "/info":
            self._send_json(200, dict({"name": "indextts-daemon", "model_version": _MODEL_VERSION, "python": sys.version.split()[0]}, **model_status()))
        elif path == "/model/status":
            self._send_json(200, model_status())
        else:
            self._send_json(404, {"error": "unknown endpoint: " + path})

    def do_POST(self):
        path = self.path.split("?", 1)[0].rstrip("/") or "/"
        try:
            payload = self._read_json()
        except Exception as e:
            self._send_json(400, {"error": "invalid JSON body: " + str(e)})
            return
        try:
            if path == "/synthesize":
                self._send_json(200, synthesize(payload))
            elif path == "/model/load":
                _lazy_load_model()
                self._send_json(200, dict({"model_loaded": True}, **model_status()))
            elif path == "/model/unload":
                _unload_model()
                self._send_json(200, {"model_loaded": False})
            elif path == "/model/download":
                self._send_json(202, dict({"started": True}, **start_model_download(force=bool(payload.get("force", False)))))
            else:
                self._send_json(404, {"error": "unknown endpoint: " + path})
        except ValueError as e:
            self._send_json(400, {"error": str(e)})
        except Exception as e:
            self._send_json(500, {"error": str(e)})


def build_server(host, port):
    return ThreadingHTTPServer((host, port), Handler)


def main(argv=None) -> int:
    # When stdout/stderr are redirected to the log file, keep lines flushed immediately.
    for stream in (sys.stdout, sys.stderr):
        try:
            stream.reconfigure(line_buffering=True)
        except Exception:
            pass

    global _MODEL_DIR, _CFG_PATH, _MODEL_VERSION, _USE_QWEN_EMO, _AUTO_DOWNLOAD
    parser = argparse.ArgumentParser(prog="indextts-daemon", description="IndexTTS local daemon")
    parser.add_argument("--host", default=DEFAULT_HOST)
    parser.add_argument("--port", type=int, default=DEFAULT_PORT)
    parser.add_argument("--model-dir", default=_default_model_dir())
    parser.add_argument("--cfg-path", default=None)
    parser.add_argument("--model-version", default="2.5")
    parser.add_argument("--no-qwen-emo", action="store_true")
    parser.add_argument("--preload", action="store_true")
    parser.add_argument("--auto-download", dest="auto_download", action="store_true",
                        help="download the model on first start (default)")
    parser.add_argument("--no-auto-download", dest="auto_download", action="store_false",
                        help="do not download the model on first start")
    parser.set_defaults(auto_download=True)
    args = parser.parse_args(argv)

    _MODEL_DIR = os.path.abspath(args.model_dir)
    _CFG_PATH = os.path.abspath(args.cfg_path) if args.cfg_path else os.path.join(_MODEL_DIR, "config.yaml")
    _MODEL_VERSION = args.model_version
    _USE_QWEN_EMO = not args.no_qwen_emo
    _AUTO_DOWNLOAD = args.auto_download

    missing = missing_model_files()
    if missing:
        print("[indextts-daemon] model missing: " + ", ".join(missing), flush=True)
        if _AUTO_DOWNLOAD:
            print("[indextts-daemon] starting background model download -> " + _MODEL_DIR, flush=True)
            start_model_download()
        else:
            print("[indextts-daemon] auto-download disabled; POST /model/download to fetch", flush=True)
    else:
        print("[indextts-daemon] model files present", flush=True)

    print("[indextts-daemon] listening on http://" + args.host + ":" + str(args.port), flush=True)
    print("[indextts-daemon] model_dir=" + _MODEL_DIR, flush=True)

    if args.preload:
        try:
            _lazy_load_model()
            print("[indextts-daemon] model preloaded", flush=True)
        except Exception as e:
            print("[indextts-daemon] preload failed (will retry on demand): " + str(e), file=sys.stderr, flush=True)

    server = build_server(args.host, args.port)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.shutdown()
        server.server_close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
