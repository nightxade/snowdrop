#!/usr/bin/env bash
# The journeys with the real snowdrop-daemon and a pretend Signal. They need two programs of the
# daemon's repository, which is beside this one. To build them, there:
#   cargo build -p sd-scenario --bin fake-signal
#   cargo build -p snowdrop-daemon --features test-seams --target-dir target/scenario-daemon
# Or say where they are with $SNOWDROP_FAKE_SIGNAL_BIN and $SNOWDROP_DAEMON_BIN.
# With --if-built it says that it did nothing where they are missing, and does not fail.
set -euo pipefail
cd "$(dirname "$0")"

built=../../snowdrop-daemon/target
for program in "${SNOWDROP_FAKE_SIGNAL_BIN:-$built/debug/fake-signal}" \
  "${SNOWDROP_DAEMON_BIN:-$built/scenario-daemon/debug/snowdrop-daemon}"; do
  if [[ ! -x $program ]]; then
    echo "NOT RUN: the journeys with the daemon. There is no $program: see native/daemon.sh." >&2
    [[ ${1-} == --if-built ]] && exit 0
    exit 1
  fi
done
[[ ${1-} == --if-built ]] && shift
cargo clippy -p snowdrop-program --features daemon --test daemon --quiet -- -D warnings
# The program that the journeys start. `cargo test --examples` would leave the one from before.
cargo build -p snowdrop-program --features daemon --examples --quiet
cargo test -p snowdrop-program --features daemon --test daemon --quiet -- "$@"
