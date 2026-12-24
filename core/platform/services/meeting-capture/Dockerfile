# syntax=docker/dockerfile:1
# The meeting capture worker (core/platform/services/meeting-capture): a headful Chromium inside Xvfb joins a Google Meet
# call as a guest; PulseAudio and ffmpeg record only the call's audio in parts; each part goes to the speech engine
# (the whisper sidecar or an OpenAI-compatible service) and the words go to the AI portal over signed callbacks.
#   docker build -t dashapp-worker-meeting-capture core/platform/services/meeting-capture
# Build context: this folder. See README.md for the settings and docker-compose.example.yml for a stack.

FROM node:22-bookworm-slim AS build
WORKDIR /app
ENV PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1
COPY package.json package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY tsconfig.json tsconfig.build.json ./
COPY src ./src
RUN npx tsc -p tsconfig.build.json && npm prune --omit=dev --no-audit --no-fund

FROM node:22-bookworm-slim
WORKDIR /app
ENV NODE_ENV=production \
    PLAYWRIGHT_BROWSERS_PATH=/ms-playwright
COPY --from=build /app/node_modules ./node_modules
COPY package.json ./
# Playwright's own Chromium (the version its protocol was made for) with the system libraries it needs. pulseaudio-utils is
# pactl. fonts-noto-core covers Latin and the Indic scripts, so a shared screen or a name is not drawn as boxes.
RUN apt-get update \
    && apt-get install -y --no-install-recommends pulseaudio pulseaudio-utils xvfb ffmpeg \
       fonts-noto-core fonts-noto-color-emoji dumb-init ca-certificates \
    && node node_modules/playwright-core/cli.js install --with-deps --no-shell chromium \
    && rm -rf /var/lib/apt/lists/* /root/.npm /tmp/*
COPY --from=build /app/dist ./dist
COPY docker-entrypoint.sh /usr/local/bin/meeting-capture-entrypoint
RUN chmod 755 /usr/local/bin/meeting-capture-entrypoint \
    && mkdir -p /work && chown node:node /work
# The browser's sandbox needs kernel features a default container does not give; the container itself is the boundary.
# Set CHROMIUM_SANDBOX=true when the container runs with a seccomp profile that allows user namespaces.
ENV PORT=2070 \
    WORK_DIR=/work \
    FFMPEG_PATH=/usr/bin/ffmpeg \
    PACTL_PATH=/usr/bin/pactl \
    CHROMIUM_SANDBOX=false \
    DISPLAY=:99 \
    HOME=/home/node \
    XDG_RUNTIME_DIR=/tmp/runtime-node
USER node
VOLUME /work
EXPOSE 2070
HEALTHCHECK --interval=30s --timeout=5s --retries=5 --start-period=30s \
  CMD ["node", "-e", "fetch('http://localhost:2070/health').then((r) => process.exit(r.ok ? 0 : 1)).catch(() => process.exit(1))"]
ENTRYPOINT ["dumb-init", "--", "meeting-capture-entrypoint"]
CMD ["node", "dist/index.js"]
