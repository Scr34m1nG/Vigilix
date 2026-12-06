FROM node:22-alpine AS web-build
WORKDIR /build
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

FROM rust:1-slim AS rust-build
WORKDIR /build
COPY server/Cargo.toml server/Cargo.lock ./
RUN mkdir src && echo "fn main() {}" > src/main.rs && cargo build --release && rm -rf src target
COPY server/ ./
RUN touch src/main.rs && cargo build --release

FROM debian:bookworm-slim AS runtime
WORKDIR /app
COPY --from=rust-build /build/target/release/vigilix /app/vigilix
COPY --from=web-build /build/build /app/web
ENV VIGILIX_DB_PATH=/data/vigilix.db \
    VIGILIX_WEB_DIR=/app/web \
    VIGILIX_BIND_ADDR=0.0.0.0:3000
RUN mkdir -p /data
VOLUME /data
EXPOSE 3000
CMD ["/app/vigilix"]
