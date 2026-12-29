# ---- Stage 1: Build Release Binary ----
FROM rust:slim-bookworm AS builder

WORKDIR /app

# Cache dependencies first
COPY Cargo.toml Cargo.lock ./
RUN mkdir -p src && echo "pub fn _dummy() {}" > src/lib.rs && echo "fn main() {}" > src/main.rs
RUN cargo build --release --bin phien_en && rm -rf src

# Copy full source, templates, SQL migrations, and embedded vocabulary JSON data
COPY src ./src
COPY templates ./templates
COPY migrations ./migrations
COPY data/vocab ./data/vocab
RUN touch src/lib.rs src/main.rs && cargo build --release --bin phien_en

# ---- Stage 2: Minimal Runtime Image ----
FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

COPY --from=builder /app/target/release/phien_en /usr/local/bin/phien_en
COPY static ./static

RUN mkdir -p /data

ENV HOST=0.0.0.0
ENV PORT=3000
ENV DATA_DIR=/data
ENV RUST_LOG=info

EXPOSE 3000

CMD ["phien_en"]
