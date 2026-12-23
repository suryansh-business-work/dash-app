# syntax=docker/dockerfile:1
# One organization portal (core/platform/portals/<PORTAL>): its Rust server and its built web app, on distroless.
#   docker build --build-arg PORTAL=crm -t dashapp-portal-crm core/platform
# docker-bake.hcl builds every portal. The build stages take no PORTAL argument, so BuildKit builds the workspace once and
# every portal image reuses it.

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
    cargo build --release --locked --workspace \
    && mkdir -p /out && for d in portals/*/; do id=$(basename "$d"); cp "target/release/portal-$id" "/out/$id"; done

FROM node:24-bookworm-slim AS web
WORKDIR /src
COPY package.json package-lock.json ./
COPY ui/package.json ./ui/
COPY sdui/web/package.json ./sdui/web/
COPY portals ./portals
RUN npm ci --no-audit --no-fund
COPY ui ./ui
COPY sdui/web ./sdui/web
COPY catalog ./catalog
RUN npm run build

FROM gcr.io/distroless/cc-debian13:nonroot
ARG PORTAL
WORKDIR /app
COPY --from=server /out/${PORTAL} /app/portal
COPY --from=web /src/portals/${PORTAL}/web/dist /app/web
ENV PORT=8080 STATIC_DIR=/app/web RUST_LOG=info
EXPOSE 8080
USER nonroot
HEALTHCHECK --interval=15s --timeout=5s --start-period=20s --retries=4 CMD ["/app/portal", "healthcheck"]
ENTRYPOINT ["/app/portal"]
