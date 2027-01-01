# Builds and tests Kryv for Linux from any computer. docs/development.md says how to use it.
# The oldest system that has WebKitGTK 4.1, because a program does not start with an older C library
# than the one that it was built with.
FROM node:26.15.1-bookworm-slim@sha256:91800df00693b328158b9ed5ed77eb28d63afdba500fed37789eed57dc17e214 AS node

FROM ubuntu:22.04@sha256:f8094bc50f643efc04935a4bc01e4050c7e117cfaefc6653c8215aa876f7762f
RUN apt-get update \
  && DEBIAN_FRONTEND=noninteractive apt-get install --yes --no-install-recommends \
    build-essential ca-certificates curl file git libayatana-appindicator3-dev librsvg2-dev libssl-dev \
    libwebkit2gtk-4.1-dev patchelf pkg-config xdg-utils \
  && rm -rf /var/lib/apt/lists/*
COPY --from=node /usr/local /usr/local
RUN npm install --global pnpm@12.30.1
RUN useradd --create-home builder
USER builder
WORKDIR /home/builder
ENV PATH=/home/builder/.cargo/bin:$PATH
RUN curl --proto '=https' --tlsv1.2 -sSf https://static.rust-lang.org/rustup/archive/1.28.2/x86_64-unknown-linux-gnu/rustup-init -o rustup-init \
  && echo "20a06e644b0d9bd2fbdbfd52d42540bdde820ea7df86e92e533c073da0cdd43c  rustup-init" | sha256sum --check \
  && chmod +x rustup-init && ./rustup-init -y --profile minimal --default-toolchain none && rm rustup-init
