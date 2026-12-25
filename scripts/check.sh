#!/bin/bash
# Every check a change must pass before it is pushed; GitHub Actions runs the same script.
#   scripts/check.sh         everything
#   scripts/check.sh web     format, lint, types, unit tests, journeys
#   scripts/check.sh rust    the desktop shell
# The journeys on snowdrop-daemon need its binaries and are separate (docs/agents/ARCHITECTURE.md).
set -euo pipefail
cd "$(dirname "$0")/.."

part=${1:-all}
case $part in all | web | rust) ;; *) echo "usage: $0 [web|rust]" >&2; exit 2 ;; esac

if [ "$part" != rust ]; then
    npm run format:check
    npm run lint
    npm run typecheck
    npm test
    # No screen in the cloud: a virtual one.
    screen=()
    if [ -z "${DISPLAY:-}" ]; then screen=(xvfb-run -a -s "-screen 0 1600x1200x24"); fi
    "${screen[@]}" npm run journeys
fi

if [ "$part" != web ]; then
    # Root ignores file permissions, so tests that make a folder read-only would fail. A cloud session may run as root.
    as_a_user=()
    if [ "$(id -u)" = 0 ]; then as_a_user=(setpriv "--bounding-set=-dac_override,-dac_read_search"); fi
    cargo clippy --locked --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
    "${as_a_user[@]}" cargo test --locked --manifest-path src-tauri/Cargo.toml --no-fail-fast
fi
