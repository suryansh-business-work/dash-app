# The speech to text sidecar of the meeting capture worker: faster-whisper behind an OpenAI-compatible
# POST /v1/audio/transcriptions, on a private network. CPU by default; see README.md (in the folder above) for a GPU.
#   docker build -t dashapp-whisper core/platform/services/meeting-capture/whisper-sidecar
FROM python:3.12-slim-bookworm

WORKDIR /srv
COPY requirements.txt ./
RUN pip install --no-cache-dir -r requirements.txt
COPY server.py ./

# The model is downloaded once into /models (a volume), so a restart does not download it again.
RUN useradd --system --uid 10001 --home-dir /srv whisper \
 && mkdir -p /models && chown whisper /models
USER whisper
ENV PYTHONUNBUFFERED=1 \
    PYTHONDONTWRITEBYTECODE=1 \
    HF_HOME=/models/hf \
    HF_HUB_DISABLE_TELEMETRY=1 \
    WHISPER_MODEL_DIR=/models \
    PORT=8000
VOLUME ["/models"]
EXPOSE 8000

HEALTHCHECK --interval=30s --timeout=5s --retries=5 --start-period=60s \
  CMD ["python", "-c", "import os,sys,urllib.request; sys.exit(0 if urllib.request.urlopen('http://127.0.0.1:%s/health' % os.environ['PORT'], timeout=4).status == 200 else 1)"]

CMD ["python", "server.py"]
