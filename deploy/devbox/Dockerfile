# tCon devbox: a dev box and tCon host, reachable only over Tailscale.
# Build: docker buildx build --platform linux/amd64 --build-arg TCON_REF=v0.3.0 -t <registry>/tcon-devbox:0.2 --push deploy/devbox
# TCON_REF is the tag (or branch/commit) of the tCon repository that tcon-host and the phone web app are built from.
ARG TCON_REPO=https://github.com/Tomkoooo/tCon.git
ARG TCON_REF=main

# Stage 1: the phone web app (dist-pwa). Install scripts stay off, like in the repository's .npmrc.
FROM node:22.12.0-bookworm-slim AS web
ARG TCON_REPO
ARG TCON_REF
RUN apt-get update && apt-get install -y --no-install-recommends git ca-certificates && rm -rf /var/lib/apt/lists/*
RUN git clone "$TCON_REPO" /src && git -C /src checkout "$TCON_REF"
WORKDIR /src
RUN npm ci --ignore-scripts && npm run build:pwa

# Stage 2: the headless host.
FROM rust:1.91.1-bookworm AS host
ARG TCON_REPO
ARG TCON_REF
RUN git clone "$TCON_REPO" /src && git -C /src checkout "$TCON_REF"
WORKDIR /src
RUN cargo build --release --locked -p tcon-host

# Stage 3: the devbox.
FROM debian:bookworm-slim

ARG TARGETARCH
ARG NODE_VERSION=22.12.0
ARG TTYD_VERSION=1.7.7
ARG RUST_TOOLCHAIN=1.91.1
ARG DEBIAN_FRONTEND=noninteractive

SHELL ["/bin/bash", "-o", "pipefail", "-c"]

# Base tools, GitHub CLI, Tailscale (official apt repos) and the Tauri Linux libs
# (same list as .github/workflows/ci.yml, so `cargo test` in src-tauri works).
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates curl gnupg xz-utils git tmux ripgrep jq sqlite3 openssh-client tini \
      build-essential pkg-config sudo less procps \
      libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf libgtk-3-dev libssl-dev \
 && install -d -m 0755 /usr/share/keyrings \
 && curl -fsSL https://cli.github.com/packages/githubcli-archive-keyring.gpg -o /usr/share/keyrings/githubcli-archive-keyring.gpg \
 && echo "deb [arch=${TARGETARCH} signed-by=/usr/share/keyrings/githubcli-archive-keyring.gpg] https://cli.github.com/packages stable main" > /etc/apt/sources.list.d/github-cli.list \
 && curl -fsSL https://pkgs.tailscale.com/stable/debian/bookworm.noarmor.gpg -o /usr/share/keyrings/tailscale-archive-keyring.gpg \
 && curl -fsSL https://pkgs.tailscale.com/stable/debian/bookworm.tailscale-keyring.list -o /etc/apt/sources.list.d/tailscale.list \
 && apt-get update \
 && apt-get install -y --no-install-recommends gh tailscale \
 && rm -rf /var/lib/apt/lists/*

# Node (official tarball, checksum verified).
RUN case "${TARGETARCH}" in \
      amd64) NODE_ARCH=x64;   NODE_SHA=22982235e1b71fa8850f82edd09cdae7e3f32df1764a9ec298c72d25ef2c164f ;; \
      arm64) NODE_ARCH=arm64; NODE_SHA=8cfd5a8b9afae5a2e0bd86b0148ca31d2589c0ea669c2d0b11c132e35d90ed68 ;; \
      *) echo "unsupported arch ${TARGETARCH}" >&2; exit 1 ;; \
    esac \
 && curl -fsSL "https://nodejs.org/dist/v${NODE_VERSION}/node-v${NODE_VERSION}-linux-${NODE_ARCH}.tar.xz" -o /tmp/node.tar.xz \
 && echo "${NODE_SHA}  /tmp/node.tar.xz" | sha256sum -c - \
 && tar -xJf /tmp/node.tar.xz -C /usr/local --strip-components=1 --no-same-owner \
 && rm /tmp/node.tar.xz

# ttyd (pinned release binary, checksum verified).
RUN case "${TARGETARCH}" in \
      amd64) TTYD_FILE=ttyd.x86_64;  TTYD_SHA=8a217c968aba172e0dbf3f34447218dc015bc4d5e59bf51db2f2cd12b7be4f55 ;; \
      arm64) TTYD_FILE=ttyd.aarch64; TTYD_SHA=b38acadd89d1d396a0f5649aa52c539edbad07f4bc7348b27b4f4b7219dd4165 ;; \
      *) echo "unsupported arch ${TARGETARCH}" >&2; exit 1 ;; \
    esac \
 && curl -fsSL "https://github.com/tsl0922/ttyd/releases/download/${TTYD_VERSION}/${TTYD_FILE}" -o /usr/local/bin/ttyd \
 && echo "${TTYD_SHA}  /usr/local/bin/ttyd" | sha256sum -c - \
 && chmod 0755 /usr/local/bin/ttyd

# Non-root user. The Claude CLI and Rust live in its home so they can update without root.
RUN useradd --create-home --uid 1000 --shell /bin/bash tcon \
 && install -d -o tcon -g tcon /work /var/lib/tailscale

USER tcon
ENV HOME=/home/tcon \
    PATH=/home/tcon/.local/bin:/home/tcon/.cargo/bin:${PATH} \
    CARGO_BUILD_JOBS=2
WORKDIR /work

# Rust (rustup, pinned toolchain + clippy).
RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain "${RUST_TOOLCHAIN}" -c clippy

# Claude CLI (native installer, installs into ~/.local).
RUN curl -fsSL https://claude.ai/install.sh | bash

# tcon-host and the web app. A copy in the home volume (~/bin/tcon-host, ~/share/tcon-web) wins over these.
COPY --from=host /src/target/release/tcon-host /usr/local/bin/tcon-host
# `tcon` (tasks, queue, `tcon job -- <cmd>`) for agents on the host.
COPY --from=host /src/target/release/tcon /usr/local/bin/tcon
COPY --from=web /src/dist-pwa /usr/local/share/tcon-web

COPY --chown=tcon:tcon entrypoint.sh cleanup.sh tcon-attach /usr/local/share/tcon-devbox/
COPY --chown=tcon:tcon tmux.conf /usr/local/share/tcon-devbox/tmux.conf

USER root
RUN chmod 0755 /usr/local/share/tcon-devbox/*.sh && ln -s /usr/local/share/tcon-devbox/cleanup.sh /usr/local/bin/tcon-cleanup
USER tcon

ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/share/tcon-devbox/entrypoint.sh"]
