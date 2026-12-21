#!/usr/bin/env bash
# Démo M2 : catalogue de diagnostics complet, fixtures défectueuses/corrigées,
# boucle fix --safe sur corpus combiné, cas non corrigeable honnête.
set -uo pipefail
source "$(dirname "$0")/env.sh"
cd "$(dirname "$0")/.."

BIN="${PAGETTE_BIN:-$CARGO_TARGET_DIR/release/pagette}"
if [ ! -x "$BIN" ]; then
  echo "Build release…"
  cargo build --release --jobs 2 || exit 1
fi
mkdir -p dist
FAIL=0
check() {
  local desc="$1"; shift
  if "$@"; then echo "  OK   $desc"; else echo "  ÉCHEC $desc"; FAIL=1; fi
}

echo "=== 1. Catalogue listable par un agent ==="
"$BIN" diagnostics > dist/demo-m2-diagnostics.json
python3 - <<'PY' || FAIL=1
import json
d = json.load(open("dist/demo-m2-diagnostics.json"))
codes = [e["code"] for e in d["diagnostics"]]
assert len(codes) == 18, codes
assert sum(1 for e in d["diagnostics"] if e["safe_fix"]) == 9
print(" ", len(codes), "codes, 9 corrections sûres ★")
PY

echo "=== 2. Fixtures : 16 défectueuses, 16 corrigées, fix ★ ==="
PAGETTE_BIN="$BIN" python3 - <<'PY' || FAIL=1
import json, os, subprocess
BIN = os.environ["PAGETTE_BIN"]
manifest = json.load(open("tests/fixtures/diagnostics/manifest.json"))
for f in manifest["fixtures"]:
    defective = f"tests/fixtures/diagnostics/{f['defective']}"
    corrected = f"tests/fixtures/diagnostics/{f['corrected']}"
    out = subprocess.run([BIN, "audit", defective], capture_output=True, text=True)
    d = json.loads(out.stdout)
    assert [x["code"] for x in d["diagnostics"]] == [f["code"]], (f["code"], d)
    out = subprocess.run([BIN, "audit", corrected], capture_output=True, text=True)
    d = json.loads(out.stdout)
    assert d["score"] == 100 and not d["diagnostics"], (f["code"], d)
    extra = ""
    if f["safe_fix"]:
        out = subprocess.run([BIN, "fix", defective, "--safe", "--dry-run"],
                             capture_output=True, text=True)
        d = json.loads(out.stdout)
        assert out.returncode == 0 and d["after"]["score"] == 100, (f["code"], d)
        extra = "fix → 100"
    print(f"  OK   {f['code']:<28} défectueux exact, corrigé 100 {extra}")
PY

echo "=== 3. Corpus combiné corrigeable : boucle fix → ré-audit ==="
"$BIN" fix tests/fixtures/diagnostics/corpus-corrigeable.json --safe --dry-run \
  > dist/demo-m2-corpus-fix.json; CODE=$?
check "fix corpus exit 0" test "$CODE" -eq 0
python3 - <<'PY' || FAIL=1
import json
d = json.load(open("dist/demo-m2-corpus-fix.json"))
print("  score", d["before"]["score"], "→", d["after"]["score"],
      "| itérations", len(d["iterations"]),
      "| diagnostics avant", [x["code"] for x in d["before"]["diagnostics"]])
assert d["after"]["score"] == 100 and not d["after"]["diagnostics"]
PY

echo "=== 4. Corpus non corrigeable : erreurs rapportées, export bloqué ==="
"$BIN" fix tests/fixtures/diagnostics/corpus-non-corrigeable.json --safe --dry-run \
  > dist/demo-m2-corpus-bloque.json; CODE=$?
check "fix non corrigeable exit 2" test "$CODE" -eq 2
"$BIN" export tests/fixtures/diagnostics/corpus-non-corrigeable.json --out dist/demo-m2-export \
  > dist/demo-m2-export.json; CODE=$?
check "export bloqué exit 2" test "$CODE" -eq 2
python3 - <<'PY' || FAIL=1
import json
d = json.load(open("dist/demo-m2-corpus-bloque.json"))
print("  restants :", [(x["code"], x["severity"]) for x in d["after"]["diagnostics"]])
assert any(x["severity"] == "error" for x in d["after"]["diagnostics"])
PY

echo "=== 5. Faux positifs : documents propres à 100 ==="
for doc in examples/exemple-complet.json examples/rapport-corrige.json; do
  "$BIN" audit "$doc" > dist/demo-m2-propre.json; CODE=$?
  check "audit $doc exit 0" test "$CODE" -eq 0
  python3 - "$doc" <<'PY' || FAIL=1
import json, sys
d = json.load(open("dist/demo-m2-propre.json"))
assert d["score"] == 100 and not d["diagnostics"], d
print("  OK  ", sys.argv[1], "score 100, zéro diagnostic")
PY
done

if [ "$FAIL" -eq 0 ]; then echo "DÉMO M2 : TOUT PASSE"; else echo "DÉMO M2 : ÉCHECS"; fi
exit "$FAIL"
