FROM rust:1.98.0-bookworm@sha256:82150a52ec202c1b14d7817e14516c392bb7f5cfebd88f1ed531cb37ebd39922 AS base

RUN echo 'deb [check-valid-until=no] https://snapshot.debian.org/archive/debian/20260901T000000Z/ bookworm main' > /etc/apt/sources.list \
    && rm /etc/apt/sources.list.d/debian.sources \
    && apt-get update \
    && apt-get install -y --no-install-recommends tmux python3 \
    && rm -rf /var/lib/apt/lists/* \
    && rustup component add clippy rustfmt

FROM base AS audit
RUN cargo install --locked --version 0.22.2 cargo-audit

FROM base
COPY --from=audit /usr/local/cargo/bin/cargo-audit /usr/local/cargo/bin/
RUN useradd --create-home --shell /bin/bash developer
WORKDIR /workspace
