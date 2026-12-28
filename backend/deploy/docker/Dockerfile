# Build dari root repo:
#   docker build -f deploy/docker/Dockerfile -t miunlock-war .

FROM rust:1-slim-bookworm AS builder
WORKDIR /src
ENV CARGO_NET_RETRY=5

# Lapisan dependency: build dengan source tiruan agar cache tidak hilang
# setiap kali kode berubah.
COPY Cargo.toml Cargo.lock ./
COPY crates/micommunity/Cargo.toml crates/micommunity/Cargo.toml
COPY crates/migate/Cargo.toml crates/migate/Cargo.toml
COPY crates/miunlock-war-core/Cargo.toml crates/miunlock-war-core/Cargo.toml
COPY crates/miunlock-war/Cargo.toml crates/miunlock-war/Cargo.toml
COPY crates/shopeepay/Cargo.toml crates/shopeepay/Cargo.toml
RUN mkdir -p crates/micommunity/src crates/migate/src crates/miunlock-war-core/src \
        crates/miunlock-war/src crates/miunlock-war/migrations crates/shopeepay/src \
    && echo '' > crates/micommunity/src/lib.rs \
    && echo '' > crates/migate/src/lib.rs \
    && echo '' > crates/miunlock-war-core/src/lib.rs \
    && echo '' > crates/shopeepay/src/lib.rs \
    && echo '' > crates/miunlock-war/src/lib.rs \
    && echo 'fn main() {}' > crates/miunlock-war/src/main.rs \
    && cargo build --release -p miunlock-war

COPY crates ./crates
RUN touch crates/*/src/lib.rs crates/miunlock-war/src/main.rs \
    && cargo build --release -p miunlock-war

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --home /var/lib/miunlock-war --shell /usr/sbin/nologin miunlock-war \
    && mkdir -p /var/lib/miunlock-war /etc/miunlock-war \
    && chown -R miunlock-war:miunlock-war /var/lib/miunlock-war

COPY --from=builder /src/target/release/miunlock-war /usr/local/bin/miunlock-war

USER miunlock-war
WORKDIR /var/lib/miunlock-war
EXPOSE 8081
ENTRYPOINT ["/usr/local/bin/miunlock-war"]
