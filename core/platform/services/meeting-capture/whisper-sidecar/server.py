"""A small speech to text server around faster-whisper, for the meeting capture worker.

It speaks the part of the OpenAI audio API the worker needs, `POST /v1/audio/transcriptions`, so the worker can use it
or any hosted service with the same code. No framework: the standard library for HTTP, faster-whisper for the model.

    POST /v1/audio/transcriptions   multipart form: file, model, language, prompt, temperature, response_format
    GET  /v1/models                 the one model it serves
    GET  /health                    {"ok": true, "ready": <model loaded>, "model": "<name>"}

Nothing is written to disk and nothing the people said is logged: a log line holds sizes and times only.
"""

import hmac
import io
import json
import os
import re
import signal
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Any, Callable, Dict, List, Optional, Tuple

FORMATS = ("json", "verbose_json", "text")


class HttpError(Exception):
    def __init__(self, status: int, message: str, kind: str = "invalid_request_error") -> None:
        super().__init__(message)
        self.status = status
        self.message = message
        self.kind = kind


def number(source: Dict[str, str], name: str, default: int, low: int, high: int) -> int:
    raw = (source.get(name) or "").strip()
    if not raw:
        return default
    try:
        value = int(raw)
    except ValueError:
        raise SystemExit(f"{name} must be a whole number")
    if not low <= value <= high:
        raise SystemExit(f"{name} must be from {low} to {high}")
    return value


class Settings:
    """What the environment says. Everything has a default that works on a plain CPU."""

    def __init__(self, env: Optional[Dict[str, str]] = None) -> None:
        source: Dict[str, str] = env if env is not None else dict(os.environ)
        get = lambda name, default: (source.get(name) or "").strip() or default  # noqa: E731
        self.model = get("WHISPER_MODEL", "small")
        self.device = get("WHISPER_DEVICE", "auto")
        self.compute_type = get("WHISPER_COMPUTE_TYPE", "int8")
        self.model_dir = get("WHISPER_MODEL_DIR", "/models")
        self.api_key = get("WHISPER_API_KEY", "")
        self.vad = get("WHISPER_VAD", "1") not in ("0", "false", "no")
        self.preload = get("WHISPER_PRELOAD", "1") not in ("0", "false", "no")
        self.port = number(source, "PORT", 8000, 1, 65535)
        self.beam_size = number(source, "WHISPER_BEAM_SIZE", 5, 1, 20)
        self.cpu_threads = number(source, "WHISPER_CPU_THREADS", 0, 0, 256)
        self.concurrency = number(source, "WHISPER_CONCURRENCY", 1, 1, 8)
        self.max_upload_mb = number(source, "WHISPER_MAX_UPLOAD_MB", 200, 1, 2048)


def parse_multipart(content_type: str, body: bytes) -> Dict[str, Tuple[Optional[str], bytes]]:
    """The fields of a multipart form as {name: (file name or None, bytes)}."""
    found = re.search(r'boundary=(?:"([^"]+)"|([^;\s]+))', content_type, re.IGNORECASE)
    if not content_type.lower().startswith("multipart/form-data") or not found:
        raise HttpError(400, "The request must be multipart form data")
    delimiter = b"--" + (found.group(1) or found.group(2)).encode("latin-1")
    fields: Dict[str, Tuple[Optional[str], bytes]] = {}
    for chunk in body.split(delimiter)[1:]:
        if chunk.startswith(b"--"):
            break
        if chunk.startswith(b"\r\n"):
            chunk = chunk[2:]
        head, separator, data = chunk.partition(b"\r\n\r\n")
        if not separator:
            continue
        if data.endswith(b"\r\n"):
            data = data[:-2]
        disposition = ""
        for line in head.decode("utf-8", "replace").split("\r\n"):
            if line.lower().startswith("content-disposition:"):
                disposition = line.split(":", 1)[1]
        name = re.search(r'\bname="([^"]*)"', disposition)
        if not name:
            continue
        filename = re.search(r'\bfilename="([^"]*)"', disposition)
        fields[name.group(1)] = (filename.group(1) if filename else None, data)
    return fields


def text_field(fields: Dict[str, Tuple[Optional[str], bytes]], name: str) -> str:
    value = fields.get(name)
    return value[1].decode("utf-8", "replace").strip() if value else ""


def render(response_format: str, language: str, duration: float, segments: List[Dict[str, Any]]) -> Tuple[str, str]:
    """The answer in the format asked: (content type, body)."""
    text = " ".join(s["text"] for s in segments if s["text"]).strip()
    if response_format == "text":
        return "text/plain; charset=utf-8", text + "\n"
    if response_format == "verbose_json":
        body = {"task": "transcribe", "language": language, "duration": duration, "text": text, "segments": segments}
    else:
        body = {"text": text}
    return "application/json", json.dumps(body, ensure_ascii=False)


class Transcriber:
    """Holds the model (loaded once, when first needed) and runs one part at a time per slot."""

    def __init__(self, settings: Settings, load: Optional[Callable[[Settings], Any]] = None) -> None:
        self.settings = settings
        self._load = load or load_faster_whisper
        self._model: Any = None
        self._lock = threading.Lock()
        self._slots = threading.BoundedSemaphore(settings.concurrency)

    @property
    def ready(self) -> bool:
        return self._model is not None

    def model(self) -> Any:
        with self._lock:
            if self._model is None:
                started = time.monotonic()
                self._model = self._load(self.settings)
                log("model.loaded", model=self.settings.model, seconds=round(time.monotonic() - started, 1))
            return self._model

    def run(self, audio: bytes, language: Optional[str], prompt: str, temperature: float) -> Tuple[str, float, List[Dict[str, Any]]]:
        model = self.model()
        with self._slots:
            found, info = model.transcribe(
                io.BytesIO(audio),
                language=language,
                beam_size=self.settings.beam_size,
                vad_filter=self.settings.vad,
                initial_prompt=prompt or None,
                temperature=temperature,
                condition_on_previous_text=False,
            )
            segments = [
                {
                    "id": index,
                    "start": round(float(s.start), 2),
                    "end": round(float(s.end), 2),
                    "text": s.text.strip(),
                    "avg_logprob": round(float(getattr(s, "avg_logprob", 0.0)), 3),
                    "no_speech_prob": round(float(getattr(s, "no_speech_prob", 0.0)), 3),
                }
                for index, s in enumerate(found)
            ]
        return str(getattr(info, "language", "") or ""), float(getattr(info, "duration", 0.0) or 0.0), segments


def load_faster_whisper(settings: Settings) -> Any:
    from faster_whisper import WhisperModel  # imported here so tests and `--help` need no model library

    return WhisperModel(
        settings.model,
        device=settings.device,
        compute_type=settings.compute_type,
        cpu_threads=settings.cpu_threads,
        download_root=settings.model_dir,
    )


def log(operation: str, **fields: Any) -> None:
    sys.stderr.write(json.dumps({"level": "info", "component": "whisper-sidecar", "operation": operation, **fields}) + "\n")
    sys.stderr.flush()


def allowed(header: str, key: str) -> bool:
    """Whether the Authorization header holds the key (compared in constant time). No key set: everyone."""
    if not key:
        return True
    given = header[7:] if header.lower().startswith("bearer ") else ""
    return hmac.compare_digest(given.encode(), key.encode())


def handler_for(transcriber: Transcriber) -> type:
    settings = transcriber.settings
    limit = settings.max_upload_mb * 1024 * 1024

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"
        server_version = "whisper-sidecar"

        def log_message(self, format: str, *args: Any) -> None:  # the default logs the address of every caller
            return

        def reply(self, status: int, content_type: str, body: str) -> None:
            data = body.encode("utf-8")
            self.send_response(status)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(data)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(data)

        def fail(self, error: HttpError) -> None:
            body = json.dumps({"error": {"message": error.message, "type": error.kind}})
            self.reply(error.status, "application/json", body)

        def do_GET(self) -> None:
            path = self.path.split("?")[0]
            if path == "/health":
                body = {"ok": True, "ready": transcriber.ready, "model": settings.model}
                self.reply(200, "application/json", json.dumps(body))
            elif path == "/v1/models":
                if not allowed(self.headers.get("Authorization", ""), settings.api_key):
                    return self.fail(HttpError(401, "A wrong or missing key", "authentication_error"))
                data = {"object": "list", "data": [{"id": settings.model, "object": "model"}]}
                self.reply(200, "application/json", json.dumps(data))
            else:
                self.fail(HttpError(404, "There is nothing here", "not_found"))

        def do_POST(self) -> None:
            try:
                if self.path.split("?")[0] != "/v1/audio/transcriptions":
                    raise HttpError(404, "There is nothing here", "not_found")
                if not allowed(self.headers.get("Authorization", ""), settings.api_key):
                    raise HttpError(401, "A wrong or missing key", "authentication_error")
                length = int(self.headers.get("Content-Length") or 0)
                if length <= 0:
                    raise HttpError(400, "The request has no body")
                if length > limit:
                    self.close_connection = True
                    raise HttpError(413, "The file is too large")
                started = time.monotonic()
                body = self.rfile.read(length)
                fields = parse_multipart(self.headers.get("Content-Type", ""), body)
                audio = fields.get("file")
                if not audio or not audio[1]:
                    raise HttpError(400, "The form has no file")
                response_format = text_field(fields, "response_format") or "json"
                if response_format not in FORMATS:
                    raise HttpError(400, "response_format must be one of: " + ", ".join(FORMATS))
                language = text_field(fields, "language") or None
                try:
                    temperature = float(text_field(fields, "temperature") or 0)
                except ValueError:
                    raise HttpError(400, "temperature must be a number")
                detected, duration, segments = transcriber.run(audio[1], language, text_field(fields, "prompt"), temperature)
                content_type, answer = render(response_format, language or detected, duration, segments)
                log("transcribed", bytes=len(audio[1]), seconds=round(duration, 1), segments=len(segments), took=round(time.monotonic() - started, 1))
                self.reply(200, content_type, answer)
            except HttpError as error:
                self.fail(error)
            except Exception as error:  # the model library may fail in many ways; say none of them to the caller
                log("failed", kind=type(error).__name__)
                self.fail(HttpError(500, "The audio could not be turned into text", "server_error"))

    return Handler


def serve(settings: Settings, transcriber: Optional[Transcriber] = None) -> ThreadingHTTPServer:
    transcriber = transcriber or Transcriber(settings)
    server = ThreadingHTTPServer(("0.0.0.0", settings.port), handler_for(transcriber))
    server.daemon_threads = True
    if settings.preload:
        threading.Thread(target=transcriber.model, name="preload", daemon=True).start()
    return server


def main() -> None:
    settings = Settings()
    server = serve(settings)
    log("started", port=settings.port, model=settings.model, device=settings.device, compute_type=settings.compute_type)
    # As the first process of a container, Python would ignore the stop signal without a handler.
    signal.signal(signal.SIGTERM, lambda *_: threading.Thread(target=server.shutdown, daemon=True).start())
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()


if __name__ == "__main__":
    main()
