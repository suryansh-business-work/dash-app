# syntax=docker/dockerfile:1
# The server tools (core/platform/workers/server-tools): a worker with no web page and no host. Tech asks it for backups,
# restores, copies and containers; it is the only program of the platform that speaks to Docker.
#   docker build -f workers/server-tools/Dockerfile -t dashapp-worker-server-tools core/platform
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
    cargo build --release --locked -p worker-server-tools && cp target/release/worker-server-tools /worker

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends procps \
    && rm -rf /var/lib/apt/lists/*
COPY --from=docker:28-cli /usr/local/bin/docker /usr/local/bin/docker
COPY --from=server /worker /app/worker
ENV STORE_DIR=/backups RUST_LOG=info
VOLUME /backups
# Root, because the Docker socket and the folders of the server are root's; compose drops every capability.
HEALTHCHECK --interval=30s --timeout=5s CMD ["/app/worker", "healthcheck"]
ENTRYPOINT ["/app/worker"]
