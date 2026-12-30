#!/usr/bin/env bash
# Every check of the native app. The golden files and the icons are written again and must not change.
set -euo pipefail
cd "$(dirname "$0")"

cargo fmt --check
python3 ported/check.py
# The scripts beside this app are checked as the rest of the TypeScript is.
(cd .. && npm run --silent format:check && npm run --silent lint && npm run --silent typecheck)
# It says what the TypeScript does, and writes only what is no longer so.
# Not beside the compiler, which takes every core there is: that made this nine times as slow.
(cd .. && npx vitest run --config native/oracle/vitest.config.ts)
git diff --exit-code --stat -- ':(glob)crates/*/tests/golden/**' crates/demo/src/content.json \
  crates/ui/src/icon/lucide.rs crates/view/src/emoji/list.tsv \
  crates/view/src/compose/names.tsv crates/view/src/settings/licences.tsv
cargo clippy --all-targets --quiet -- -D warnings
cargo test --no-run --quiet

# The journeys wait more than they work, so the other tests run beside them. A name that both have
# runs with the journeys. Each part is started for the whole workspace: another choice of crates
# would build them again with other features. Tests that need a feature have a script of their own.
tests=$(cargo metadata --no-deps --format-version 1 | node -e '
  const { packages } = JSON.parse(require("fs").readFileSync(0, "utf8"));
  for (const { name, targets } of packages)
    for (const target of targets)
      if (target.kind.includes("test") && !target["required-features"]) console.log(name, target.name);
')
journeys=$(awk '$1 ~ /-(ui|list|program)$/ { print $2 }' <<<"$tests" | sort -u)
others=$(comm -13 <(echo "$journeys") <(awk '{ print $2 }' <<<"$tests" | sort -u))
out=$(mktemp -d)
trap 'rm -r "$out"' EXIT
cargo test --quiet --no-fail-fast $(printf -- '--test %s ' $journeys) >"$out/journeys" 2>&1 &
parts=($!)
cargo test --quiet --no-fail-fast --lib --bins --examples $(printf -- '--test %s ' $others) >"$out/others" 2>&1 &
parts+=($!)
cargo test --quiet --no-fail-fast --doc >"$out/doc" 2>&1 &
parts+=($!)
failed=0
for part in "${parts[@]}"; do wait "$part" || failed=1; done
cat "$out"/*
# These start whole programs by the dozen: with the others they would wait for each other.
./daemon.sh --if-built || failed=1
exit "$failed"
