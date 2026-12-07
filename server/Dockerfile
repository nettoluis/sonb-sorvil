# syntax=docker/dockerfile:1
# Build from the repository root:
#   docker build -f server/Dockerfile -t sorvil-server .
# Lighter build on small machines (the workspace release profile uses fat LTO):
#   docker build -f server/Dockerfile --build-arg CARGO_BUILD_JOBS=2 \
#     --build-arg CARGO_PROFILE_RELEASE_LTO=thin -t sorvil-server .

ARG RUST_VERSION=1

FROM rust:${RUST_VERSION}-slim-trixie AS build
ARG CARGO_BUILD_JOBS=2
ARG CARGO_PROFILE_RELEASE_LTO=fat
ARG CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
ENV CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS} \
    CARGO_PROFILE_RELEASE_LTO=${CARGO_PROFILE_RELEASE_LTO} \
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS=${CARGO_PROFILE_RELEASE_CODEGEN_UNITS}
WORKDIR /src
# The whole workspace manifest set is needed; only sorvil-server is compiled.
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY server ./server
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p sorvil-server \
 && cp target/release/sorvil-server /usr/local/bin/sorvil-server

FROM debian:trixie-slim
# ca-certificates: TLS roots for the ISBN providers.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --user-group --home-dir /data --shell /usr/sbin/nologin sorvil \
 && mkdir -p /data \
 && chown sorvil:sorvil /data
COPY --from=build /usr/local/bin/sorvil-server /usr/local/bin/sorvil-server

ENV DATABASE_URL=sqlite:///data/sorvil.db \
    BIND_ADDR=0.0.0.0:8080 \
    RUST_LOG=sorvil_server=info,tower_http=info
# JWT_SECRET (optional): generated and kept in /data/jwt_secret when unset.
# REGISTRATION_CODE (optional): invite code required to register.

USER sorvil
WORKDIR /data
VOLUME ["/data"]
EXPOSE 8080
STOPSIGNAL SIGTERM
ENTRYPOINT ["/usr/local/bin/sorvil-server"]
