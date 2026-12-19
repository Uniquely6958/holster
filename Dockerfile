FROM rust:1.85-bookworm AS build

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates libssl-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*

RUN cargo install monolith --locked

WORKDIR /src
COPY Cargo.toml ./
COPY src ./src
RUN cargo build --release

FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates libssl3 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --create-home holster \
    && mkdir -p /data \
    && chown holster:holster /data

COPY --from=build /src/target/release/holster /usr/local/bin/holster
COPY --from=build /usr/local/cargo/bin/monolith /usr/local/bin/monolith

ENV HOLSTER_DATA=/data
ENV HOLSTER_ADDR=0.0.0.0:8080
ENV HOLSTER_CONFIG=/data/holster.conf
VOLUME ["/data"]
EXPOSE 8080
USER holster
ENTRYPOINT ["/usr/local/bin/holster"]