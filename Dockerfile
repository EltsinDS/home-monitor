FROM node:26-bookworm-slim AS ui
WORKDIR /ui
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci --ignore-scripts
COPY frontend/ ./
RUN npm run check && npm run build

FROM rust:1.100.1-slim-bookworm AS build
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY --from=ui /ui/dist ./frontend/dist
COPY docs ./docs
COPY llms.txt ./llms.txt
ARG CARGO_NET_OFFLINE=false
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/target \
    cargo build --release --locked && cp /app/target/release/home-monitor /home-monitor

FROM debian:bookworm-slim
COPY --from=build /home-monitor /usr/local/bin/home-monitor
USER 65534:65534
EXPOSE 19888
ENTRYPOINT ["/usr/local/bin/home-monitor"]
CMD ["web"]
