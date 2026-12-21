#!/usr/bin/env bash
# Release LOCALE pagette (M5) : build release hors ligne, audit licences
# + SBOM, archive de distribution et empreintes SHA-256 dans dist/release/.
# Ne crée aucun dépôt, ne pousse rien, ne publie rien : la publication
# est le geste du mainteneur (voir docs/PUBLICATION.md).
set -euo pipefail
source "$(dirname "$0")/env.sh"

VERSION="$(python3 - <<'PY'
import re, pathlib
text = pathlib.Path("Cargo.toml").read_text()
print(re.search(r'\[workspace\.package\][^[]*?^version = "([^"]+)"', text, re.S|re.M).group(1))
PY
)"
TARGET="$(rustc -vV | sed -n 's/^host: //p')"
echo "pagette $VERSION — cible $TARGET — release locale uniquement"

cargo build --release --locked --offline --jobs 2
BIN="${CARGO_TARGET_DIR:-target}/release/pagette"
"$BIN" doctor > /dev/null
echo "doctor : OK ($("$BIN" doctor | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d["version"], d["schema"])'))"

mkdir -p dist/release
python3 scripts/audit-licences.py \
  --sbom dist/release/sbom.cdx.json \
  --rapport dist/release/audit-licences.json > dist/release/audit-licences.log

python3 scripts/package-release.py \
  --binary "$BIN" --version "$VERSION" --target "$TARGET" \
  --out-dir dist/release --sbom dist/release/sbom.cdx.json

cd dist/release
sha256sum pagette-"$VERSION"-"$TARGET".tar.gz sbom.cdx.json > SHA256SUMS
sha256sum -c SHA256SUMS
cd - > /dev/null
echo "release locale prête dans dist/release/ — rien n'a été publié."
ls -lh dist/release/
