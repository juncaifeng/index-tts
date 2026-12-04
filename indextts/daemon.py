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

DEFAULT_HOST = "127.0.0.1"
DEFAULT_PORT = 17860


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
    return {
        "model_loaded": loaded,
        "model_dir": _MODEL_DIR,
        "model_version": _MODEL_VERSION,
        "torch_available": torch_available,
        "cuda_available": cuda,
        "device": device,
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
            raise RuntimeError("config not found: " + str(_CFG_PATH) + " (is the model package installed?)")
        try:
            from indextts.infer_v2_5 import IndexTTS2
        except Exception as e:
            raise RuntimeError("failed to import indextts.infer_v2_5: " + str(e)) from e
        _MODEL = IndexTTS2(
            cfg_path=_CFG_PATH,
            model_dir=_MODEL_DIR,
            use_bf16=False,
            use_qwen_emo=_USE_QWEN_EMO,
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
            else:
                self._send_json(404, {"error": "unknown endpoint: " + path})
        except ValueError as e:
            self._send_json(400, {"error": str(e)})
        except Exception as e:
            self._send_json(500, {"error": str(e)})


def build_server(host, port):
    return ThreadingHTTPServer((host, port), Handler)


def main(argv=None) -> int:
    global _MODEL_DIR, _CFG_PATH, _MODEL_VERSION, _USE_QWEN_EMO
    parser = argparse.ArgumentParser(prog="indextts-daemon", description="IndexTTS local daemon")
    parser.add_argument("--host", default=DEFAULT_HOST)
    parser.add_argument("--port", type=int, default=DEFAULT_PORT)
    parser.add_argument("--model-dir", default=os.environ.get("INDEXTTS_MODEL_DIR", "checkpoints"))
    parser.add_argument("--cfg-path", default=None)
    parser.add_argument("--model-version", default="2.5")
    parser.add_argument("--no-qwen-emo", action="store_true")
    parser.add_argument("--preload", action="store_true")
    args = parser.parse_args(argv)

    _MODEL_DIR = os.path.abspath(args.model_dir)
    _CFG_PATH = os.path.abspath(args.cfg_path) if args.cfg_path else os.path.join(_MODEL_DIR, "config.yaml")
    _MODEL_VERSION = args.model_version
    _USE_QWEN_EMO = not args.no_qwen_emo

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
