# syntax=docker/dockerfile:1
# The reel renderer (core/platform/workers/reel-render): a worker with no web page and no host. It hears export jobs on
# RabbitMQ, makes the videos with FFmpeg and keeps them in Uploads.
#   docker build -f workers/reel-render/Dockerfile -t dashapp-worker-reel-render core/platform
#   docker buildx bake -f core/platform/docker-bake.hcl workers
# CI builds the binary first and uses Dockerfile.ci.

FROM rust:1-bookworm AS server
RUN apt-get update && apt-get install -y --no-install-recommends cmake clang && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY catalog ./catalog
COPY engine ./engine
COPY sdui/rust ./sdui/rust
COPY portals ./portals
COPY workers ./workers
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p worker-reel-render && cp target/release/worker-reel-render /worker

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ffmpeg fonts-dejavu-core ca-certificates \
    && rm -rf /var/lib/apt/lists/* && useradd --system --uid 65532 --home-dir /work worker \
    && install -d -o worker -g worker /work
COPY --from=server /worker /app/worker
ENV WORK_DIR=/work RUST_LOG=info
VOLUME /work
USER worker
ENTRYPOINT ["/app/worker"]
