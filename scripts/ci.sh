#!/usr/bin/env bash
# CI locale : fmt, clippy -D warnings, tests, audit licences du lockfile.
# Preuves M5 (binaire release) : scripts/corpus.sh, scripts/fuzz.sh,
# scripts/acceptance-skill.sh — aussi dans le job « preuves » de
# .github/workflows/ci.yml.
set -euo pipefail
source "$(dirname "$0")/env.sh"
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --jobs 2 -- -D warnings
cargo test --workspace --jobs 2
python3 scripts/audit-licences.py \
  --sbom dist/sbom.cdx.json --rapport dist/audit-licences.json > dist/audit-licences.log
echo "CI locale : OK"
