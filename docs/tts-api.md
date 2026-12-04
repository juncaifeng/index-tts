# IndexTTS 2.5 TTS API

OpenAI-compatible service, default port **8189**.

## 启动

```bash
docker run -d --gpus all -p 8189:8189 \
  -v /opt/index-tts/checkpoints:/app/checkpoints \
  -v /opt/index-tts/voices:/app/voices \
  --name indextts-tts ghcr.io/juncaifeng/index-tts:2.5
```

WebUI（可选，会占用同一份显存，不能和 API 同时跑）：

```bash
docker run ... <image> python webui.py --host 0.0.0.0 --port 7860 \
  --model_dir /app/checkpoints --version 2.5 --fp16
```

## 合成

```bash
curl -X POST http://127.0.0.1:8189/v1/audio/speech \
  -H "Content-Type: application/json" \
  -d '{"model":"tts-1","input":"今天 AI 圈三件大事。","voice":"male","response_format":"wav"}' \
  -o out.wav
```

字段：`input`、`voice`、`response_format`(wav/mp3/ogg)、`speed`(0.5-2.0)、
`reference_audio`（路径或 data URI，临时克隆）、`lang`(默认 ZH)。

## 音色管理

```bash
# 上传/覆盖
curl -X POST http://127.0.0.1:8189/v1/voices \
  -F "name=male" -F "reference_text=参考音原文" \
  -F "file=@male.wav"

# 列表
curl http://127.0.0.1:8189/v1/voices

# 删除
curl -X DELETE http://127.0.0.1:8189/v1/voices/male
```

上传会自动转成 24kHz 单声道 wav，并清空嗓音缓存。

## 其他

- `GET /health`
- `GET /v1/models`

## 视频流水线接入

```bash
TTS_API=http://127.0.0.1:8189 TTS_VOICE=male \
python3 make_video.py --script work/script.json --out out/news.mp4
```
