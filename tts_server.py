"""OpenAI-compatible TTS service for IndexTTS 2.5."""
import asyncio, base64, os, re, subprocess, time, uuid
from typing import Optional

import torch
from fastapi import FastAPI, File, Form, HTTPException, Response as FastAPIResponse, UploadFile
from fastapi.responses import Response
from pydantic import BaseModel, ConfigDict
from starlette.concurrency import run_in_threadpool
import metrics_lite as metrics

from indextts.infer_v2_5 import IndexTTS2

MODEL_DIR = os.environ.get("MODEL_DIR", "/app/checkpoints")
VOICE_DIR = os.environ.get("VOICE_DIR", "/app/voices")
DEVICE = "cuda" if torch.cuda.is_available() else "cpu"

app = FastAPI(title="IndexTTS 2.5 OpenAI-compatible API")


lock = asyncio.Lock()

print(f">> loading IndexTTS2 from {MODEL_DIR} on {DEVICE}", flush=True)
tts = IndexTTS2(
    cfg_path=os.path.join(MODEL_DIR, "config.yaml"),
    model_dir=MODEL_DIR,
    use_bf16=True,
    device=DEVICE,
    use_cuda_kernel=False,
    use_qwen_emo=False,
)
print(">> model ready", flush=True)


class SpeechRequest(BaseModel):
    model_config = ConfigDict(extra="allow")
    model: str = "tts-1"
    input: str
    voice: str = "default"
    response_format: str = "wav"
    speed: float = 1.0
    lang: str = "ZH"
    reference_audio: Optional[str] = None
    reference_text: Optional[str] = None


def clear_spk_cache():
    for attr in ("cache_spk_cond", "cache_spk_audio_prompt"):
        if hasattr(tts, attr):
            setattr(tts, attr, None)


def valid_name(name: str) -> bool:
    return bool(re.fullmatch(r"[A-Za-z0-9_-]{1,32}", name or ""))


def list_voices():
    out = {}
    if os.path.isdir(VOICE_DIR):
        for name in sorted(os.listdir(VOICE_DIR)):
            stem, ext = os.path.splitext(name)
            if ext.lower() in (".wav", ".mp3", ".flac", ".m4a"):
                txt = os.path.join(VOICE_DIR, stem + ".txt")
                out[stem] = {
                    "path": os.path.join(VOICE_DIR, name),
                    "reference_text": open(txt, encoding="utf-8").read().strip() if os.path.exists(txt) else "",
                }
    return out


def resolve_reference(req: SpeechRequest):
    if req.reference_audio:
        ref = req.reference_audio
        if ref.startswith("data:"):
            b64 = ref.split(",", 1)[1]
            path = f"/tmp/ref-{uuid.uuid4().hex[:8]}.wav"
            with open(path, "wb") as f:
                f.write(base64.b64decode(b64))
            return path
        if os.path.isfile(ref):
            return ref
        raise HTTPException(400, f"reference_audio not found: {ref}")
    voices = list_voices()
    if req.voice in voices:
        return voices[req.voice]["path"]
    if voices and req.voice in ("default", "alloy", "echo"):
        return next(iter(voices.values()))["path"]
    raise HTTPException(400, f"unknown voice '{req.voice}', available: {sorted(voices)}")


def synth(text, ref, lang, duration_factor, out_path):
    tts.infer(spk_audio_prompt=ref, text=text, output_path=out_path, lang=lang,
              verbose=False, duration_factor=duration_factor, text_normalization=True)
    return out_path


@app.get("/metrics")
def metrics_endpoint():
    metrics.gauge("tts_voices", len(list_voices()), help_text="Registered voices")
    return FastAPIResponse(metrics.render(), media_type="text/plain; version=0.0.4; charset=utf-8")


@app.get("/health")
def health():
    return {"status": "ok", "device": DEVICE, "voices": sorted(list_voices())}


@app.get("/models")
@app.get("/v1/models")
def models():
    return {"object": "list", "data": [{"id": "tts-1", "object": "model", "owned_by": "indextts"}]}


@app.get("/v1/voices")
def voices():
    return {"voices": [{"id": k, "reference_text": v["reference_text"]} for k, v in list_voices().items()]}


@app.post("/v1/voices")
async def upload_voice(name: str = Form(...), file: UploadFile = File(...), reference_text: str = Form("")):
    if not valid_name(name):
        raise HTTPException(400, "name must match [A-Za-z0-9_-]{1,32}")
    data = await file.read()
    if not data:
        raise HTTPException(400, "empty file")
    if len(data) > 20 * 1024 * 1024:
        raise HTTPException(413, "file larger than 20MB")
    ext = os.path.splitext(file.filename or "audio.wav")[1] or ".wav"
    raw = f"/tmp/up-{uuid.uuid4().hex[:8]}{ext}"
    with open(raw, "wb") as f:
        f.write(data)
    dst = os.path.join(VOICE_DIR, name + ".wav")
    try:
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", raw, "-ar", "24000", "-ac", "1", dst], check=True)
    except subprocess.CalledProcessError:
        raise HTTPException(400, "cannot decode audio (need wav/mp3/flac/m4a)")
    finally:
        if os.path.exists(raw):
            os.remove(raw)
    if reference_text:
        with open(os.path.join(VOICE_DIR, name + ".txt"), "w", encoding="utf-8") as f:
            f.write(reference_text)
    clear_spk_cache()
    return {"id": name, "path": dst, "reference_text": reference_text}


@app.delete("/v1/voices/{name}")
def delete_voice(name: str):
    if not valid_name(name):
        raise HTTPException(400, "invalid name")
    removed = []
    for ext in (".wav", ".mp3", ".flac", ".m4a", ".txt"):
        p = os.path.join(VOICE_DIR, name + ext)
        if os.path.exists(p):
            os.remove(p)
            removed.append(ext)
    if not removed:
        raise HTTPException(404, f"voice '{name}' not found")
    clear_spk_cache()
    return {"deleted": name, "files": removed}


@app.post("/v1/audio/speech")
async def speech(req: SpeechRequest):
    if not req.input.strip():
        raise HTTPException(400, "input is empty")
    fmt = req.response_format.lower()
    if fmt not in ("wav", "mp3", "ogg"):
        raise HTTPException(400, "response_format must be wav/mp3/ogg")

    ref = resolve_reference(req)
    speed = max(0.5, min(2.0, req.speed or 1.0))
    metrics.inc("tts_characters_total", {"voice": req.voice}, len(req.input), "Characters synthesized")
    tmp_wav = f"/tmp/tts-{uuid.uuid4().hex[:10]}.wav"
    started = time.time()
    try:
        async with lock:
            await run_in_threadpool(synth, req.input, ref, req.lang, 1.0 / speed, tmp_wav)
        if fmt == "wav":
            data = open(tmp_wav, "rb").read()
            media = "audio/wav"
        else:
            out = tmp_wav.replace(".wav", "." + fmt)
            subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", tmp_wav, out], check=True)
            data = open(out, "rb").read()
            os.remove(out)
            media = "audio/mpeg" if fmt == "mp3" else "audio/ogg"
        elapsed = time.time() - started
        metrics.inc("tts_requests_total", {"voice": req.voice, "status": "ok"}, 1, "TTS requests")
        metrics.observe("tts_latency_seconds", elapsed, {"voice": req.voice}, "TTS latency")
        print(f">> {len(req.input)} chars, voice={req.voice}, {elapsed:.2f}s", flush=True)
        return Response(content=data, media_type=media)
    except HTTPException:
        metrics.inc("tts_requests_total", {"voice": req.voice, "status": "error"}, 1, "TTS requests")
        raise
    except Exception:
        metrics.inc("tts_requests_total", {"voice": req.voice, "status": "error"}, 1, "TTS requests")
        raise
    finally:
        if os.path.exists(tmp_wav):
            os.remove(tmp_wav)


if __name__ == "__main__":
    import uvicorn
    uvicorn.run(app, host="0.0.0.0", port=int(os.environ.get("PORT", "8189")))
