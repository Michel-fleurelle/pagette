#!/usr/bin/env bash
# Parité prototype rejouée par le binaire Rust pagette, avec assertions.
# Contrat : audit défectueux 26,1 mm score 75 exit 2, export bloqué,
# fix --safe, re-audit score 100, exports PDF+DOCX, aperçu PNG.
set -uo pipefail
source "$(dirname "$0")/env.sh"

BIN="${PAGETTE_BIN:-$CARGO_TARGET_DIR/release/pagette}"
if [ ! -x "$BIN" ]; then
  echo "Build release…"
  cargo build --release --jobs 2 || exit 1
fi
mkdir -p dist apercu
FAIL=0
check() { # check <description> <condition...>
  local desc="$1"; shift
  if "$@"; then echo "  OK   $desc"; else echo "  ÉCHEC $desc"; FAIL=1; fi
}

echo "=== 0. Doctor ==="
"$BIN" doctor > dist/demo-doctor.json; echo "exit=$?"
python3 -c "import json;d=json.load(open('dist/demo-doctor.json'));print(d['engine'],d['version'],'|',d['backend'])"

echo "=== 1. Validation du document défectueux ==="
"$BIN" validate examples/rapport-defectueux.json > dist/demo-validate.json; CODE=$?
echo "exit=$CODE (attendu 0)"
check "validate exit 0" test "$CODE" -eq 0

echo "=== 2. Audit : débordement mesuré sur le rendu ==="
START=$(date +%s%3N)
"$BIN" audit examples/rapport-defectueux.json > dist/demo-audit.json; CODE=$?
END=$(date +%s%3N)
echo "exit=$CODE (attendu 2) — durée murale $((END-START)) ms"
cat dist/demo-audit.json
check "audit exit 2" test "$CODE" -eq 2
python3 - <<'PY' || FAIL=1
import json
d = json.load(open("dist/demo-audit.json"))
diag = d["diagnostics"][0]
assert d["pages"] == 3 and d["score"] == 75, d
assert diag["code"] == "TABLE_OVERFLOW_X" and diag["block"] == "ventes" and diag["page"] == 2
assert diag["measure"]["overflow_mm"] == 26.1, diag["measure"]
assert diag["bbox_mm"]["width"] == 200.2 and diag["bbox_mm"]["x"] == 17.9, diag["bbox_mm"]
print("  OK   parité audit : 26,1 mm, page 2, score 75, bbox 17,9/200,2")
PY

echo "=== 3. Export bloqué avant correction ==="
"$BIN" export examples/rapport-defectueux.json --out dist > dist/demo-export-bloque.json; CODE=$?
echo "exit=$CODE (attendu 2)"
check "export bloqué exit 2" test "$CODE" -eq 2
python3 -c "
import json; d=json.load(open('dist/demo-export-bloque.json'))
assert d['blocked'] and d['reason']=='diagnostics_bloquants' and d['score']==75
print('  OK   refus explicite diagnostics_bloquants')"

echo "=== 4. Correction sûre + re-audit ==="
START=$(date +%s%3N)
"$BIN" fix examples/rapport-defectueux.json --safe --out examples/rapport-corrige.json > dist/demo-fix.json; CODE=$?
END=$(date +%s%3N)
echo "exit=$CODE (attendu 0) — durée murale $((END-START)) ms"
check "fix exit 0" test "$CODE" -eq 0
python3 - <<'PY' || FAIL=1
import json
d = json.load(open("dist/demo-fix.json"))
assert d["before"]["score"] == 75 and d["after"]["score"] == 100, d
assert d["after"]["diagnostics"] == [] and d["after"]["pages"] == 3
widths = [(c["from"], c["to"]) for c in d["changes"]]
assert widths == [("80mm", "69.6mm"), ("55mm", "47.9mm"), ("65mm", "56.5mm")], widths
fixed = json.load(open("examples/rapport-corrige.json"))
assert fixed["schema"] == "pagette/0.1"
print("  OK   parité fix : 75 -> 100, colonnes 69,6/47,9/56,5, schéma migré")
PY

echo "=== 5. Audit du document corrigé ==="
"$BIN" audit examples/rapport-corrige.json > dist/demo-audit-corrige.json; CODE=$?
echo "exit=$CODE (attendu 0)"
check "audit corrigé exit 0" test "$CODE" -eq 0
python3 -c "
import json; d=json.load(open('dist/demo-audit-corrige.json'))
assert d['ok'] and d['score']==100 and d['pages']==3 and d['diagnostics']==[]
print('  OK   score 100, 3 pages, zéro diagnostic')"

echo "=== 6. Export PDF + DOCX, aperçu PNG ==="
START=$(date +%s%3N)
"$BIN" export examples/rapport-corrige.json --to pdf,docx --out dist > dist/demo-export.json; CODE=$?
END=$(date +%s%3N)
echo "exit=$CODE (attendu 0) — durée murale $((END-START)) ms"
cat dist/demo-export.json
check "export exit 0" test "$CODE" -eq 0
"$BIN" preview examples/rapport-corrige.json --out apercu > dist/demo-preview.json; CODE=$?
check "preview exit 0" test "$CODE" -eq 0
ls -lh dist/rapport-ventes-2026.pdf dist/rapport-ventes-2026.docx apercu/*.png
python3 - <<'PY' || FAIL=1
import zipfile
z = zipfile.ZipFile("dist/rapport-ventes-2026.docx")
assert z.testzip() is None
names = set(z.namelist())
for part in ["word/document.xml", "word/styles.xml", "word/numbering.xml",
             "word/header1.xml", "word/footer1.xml"]:
    assert part in names, part
doc = z.read("word/document.xml").decode()
assert "Heading1" in doc and "69.6" not in doc  # largeurs en twips, pas en mm
assert doc.count("<w:tbl>") >= 2  # encadré + tableau
assert "Planner Business 2027" in doc and "tblHeader" in doc
pdf = open("dist/rapport-ventes-2026.pdf", "rb").read()
assert pdf.startswith(b"%PDF") and len(pdf) > 10000
print("  OK   DOCX valide (styles, tableau, en-tête répété), PDF présent")
PY

echo "=== 7. Exemple complet (image, colonnes, fusion) ==="
"$BIN" audit examples/exemple-complet.json > dist/demo-exemple.json; CODE=$?
echo "exit=$CODE"
python3 -c "
import json; d=json.load(open('dist/demo-exemple.json'))
print('  pages', d['pages'], 'score', d['score'], 'diagnostics', [x['code'] for x in d['diagnostics']])"

echo "=== 8. MCP / serve implémentés (M4, voir scripts/demo-m4.sh) ==="
"$BIN" mcp --help >/dev/null; CODE=$?; echo "mcp --help exit=$CODE (attendu 0)"
check "mcp --help exit 0" test "$CODE" -eq 0
"$BIN" serve --help >/dev/null; CODE=$?; echo "serve --help exit=$CODE (attendu 0)"
check "serve --help exit 0" test "$CODE" -eq 0

if [ "$FAIL" -ne 0 ]; then
  echo "=== DÉMO EN ÉCHEC ==="
  exit 1
fi
echo "=== Démonstration terminée : parité CLI prouvée ==="
