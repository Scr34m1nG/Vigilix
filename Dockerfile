FROM node:22-alpine AS web-build
WORKDIR /build
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

FROM rust:1-slim AS rust-build
WORKDIR /build
COPY server/Cargo.toml server/Cargo.lock ./
RUN mkdir src && echo "fn main() {}" > src/main.rs && cargo build --release && rm -rf src
COPY server/ ./
RUN touch src/main.rs && cargo build --release

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends curl \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY --from=rust-build /build/target/release/vigilix /app/vigilix
COPY --from=web-build /build/build /app/web

ENV VIGILIX_DB_PATH=/data/vigilix.db \
    VIGILIX_WEB_DIR=/app/web \
    VIGILIX_BIND_ADDR=0.0.0.0:8080

# shortcut: runs as root because the existing /data volume on Coolify is root-owned;
# switching to non-root needs a one-time `chown -R 10001:10001 /data` on the host first.
RUN mkdir -p /data

VOLUME /data
EXPOSE 8080

# Unauthenticated SPA index (the only route outside the login wall).
# shortcut: probes 127.0.0.1 with the port from VIGILIX_BIND_ADDR, so a bind to a
# specific non-loopback host would report unhealthy; default 0.0.0.0 is fine.
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
    CMD curl -fsS "http://127.0.0.1:${VIGILIX_BIND_ADDR##*:}/" -o /dev/null || exit 1

CMD ["/app/vigilix"]
