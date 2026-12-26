#!/usr/bin/env bash
# Every check of the native app. The golden files and the icons are written again and must not change.
set -euo pipefail
cd "$(dirname "$0")"
cargo fmt --check
cargo clippy --all-targets --quiet -- -D warnings
cargo test --quiet
(cd .. && npx vitest run --config native/oracle/vitest.config.ts)
git diff --exit-code --stat -- 'crates/*/tests/golden' crates/demo/src/content.json crates/ui/src/icon/lucide.rs
