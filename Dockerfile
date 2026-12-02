FROM ubuntu:24.04 AS builder

RUN apt-get update \
    && apt-get install -y --no-install-recommends build-essential ca-certificates curl libdbus-1-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*

ENV CARGO_HOME=/usr/local/cargo RUSTUP_HOME=/usr/local/rustup
ENV PATH="$CARGO_HOME/bin:$PATH"
RUN curl --fail --silent --show-error --location --retry 3 https://sh.rustup.rs -o /tmp/rustup.sh \
    && sh /tmp/rustup.sh -y --default-toolchain none --profile minimal --no-modify-path \
    && rm /tmp/rustup.sh

WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY apps ./apps
COPY crates ./crates
RUN cargo build --locked --release -p novel-translate

FROM ubuntu:24.04

WORKDIR /workspace
COPY --from=builder /src/target/release/novel-translate-cli /usr/local/bin/novel-translate-cli
ENTRYPOINT ["novel-translate-cli"]
