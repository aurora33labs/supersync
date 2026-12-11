# syntax=docker/dockerfile:1
FROM node:24-bookworm-slim AS web
WORKDIR /web
COPY apps/web/package.json apps/web/package-lock.json ./
COPY apps/web/vendor ./vendor
RUN npm ci
COPY apps/web ./
RUN npm run build

FROM rust:1.96-bookworm AS builder
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates ./crates
COPY apps/desktop/src-tauri ./apps/desktop/src-tauri
COPY docs ./docs
# Shown as version.commit in /api/aurora/health; optional.
ARG SUPERSYNC_COMMIT=""
ENV SUPERSYNC_COMMIT=$SUPERSYNC_COMMIT
# Dependencies and build products stay in BuildKit cache mounts between builds, so a code change
# rebuilds only this workspace; the binary is copied out because the mount is not in the layer.
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/src/target,sharing=locked \
    cargo build --release --locked -p supersync-server \
 && install -D target/release/supersync-server /out/supersync-server

FROM debian:bookworm-slim
LABEL org.opencontainers.image.title="SuperSync" \
      org.opencontainers.image.description="Self-hosted shared space for teams and their AI agents" \
      org.opencontainers.image.licenses="AGPL-3.0-or-later"
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl restic \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --uid 10001 --create-home supersync
COPY --from=builder /out/supersync-server /usr/local/bin/supersync-server
COPY --from=web /web/dist /usr/local/share/supersync/web
COPY deploy/backup.sh /usr/local/bin/supersync-backup
COPY deploy/entrypoint.sh /usr/local/bin/supersync-entrypoint
RUN chmod +x /usr/local/bin/supersync-backup /usr/local/bin/supersync-entrypoint \
 && mkdir /data && chown 10001:10001 /data
# PORT is what Railway, Render, Fly and friends inject; SUPERSYNC_BIND overrides it.
ENV PORT=8787 \
    SUPERSYNC_DATA_DIR=/data \
    SUPERSYNC_WEB_DIR=/usr/local/share/supersync/web
VOLUME ["/data"]
EXPOSE 8787
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s \
  CMD curl --fail --silent "http://127.0.0.1:${PORT}/ready" || exit 1
ENTRYPOINT ["supersync-entrypoint", "supersync-server"]
CMD ["serve"]
