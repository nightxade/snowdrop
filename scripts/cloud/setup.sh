#!/bin/bash
# Prepares a machine that has never built this project: a Claude cloud session or a GitHub Actions runner (Ubuntu 24.04
# with Node 22 or newer). Claude's cloud reads it from the environment's "Setup script" field, not from here: paste it
# again after a change. Keep it under five minutes, or the cloud stops caching its result.
set -euo pipefail

# Same as rust-toolchain.toml, which this script cannot count on finding.
toolchain=1.90.0

as_root() { if [ "$(id -u)" = 0 ]; then "$@"; else sudo "$@"; fi; }

export DEBIAN_FRONTEND=noninteractive
as_root apt-get update -q
# The desktop app, then what the journeys drive: WebKitGTK from Python, media codecs, emoji and a virtual display.
as_root apt-get install -yq --no-install-recommends \
    build-essential ca-certificates curl git pkg-config \
    libayatana-appindicator3-dev libgtk-3-dev librsvg2-dev libwebkit2gtk-4.1-dev \
    gir1.2-gtk-3.0 gir1.2-webkit2-4.1 python3-gi python3-gi-cairo \
    gstreamer1.0-libav gstreamer1.0-plugins-base gstreamer1.0-plugins-good \
    dbus fonts-noto-color-emoji libgtk-3-bin xauth xvfb

if ! command -v rustup >/dev/null; then
    curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none
    # shellcheck disable=SC1091
    . "$HOME/.cargo/env"
fi
rustup toolchain install "$toolchain" --profile minimal --component clippy
rustup default "$toolchain"

# Downloads are worth caching too, when the code is already here.
if [ -f package-lock.json ]; then
    npm ci
    cargo fetch --locked --manifest-path src-tauri/Cargo.toml
fi
