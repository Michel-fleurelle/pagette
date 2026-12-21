#!/usr/bin/env bash
# Démo M3 : DOCX natif (champ TOC, colonnes Word, fusions) et ouverture
# réelle par LibreOffice headless sur le corpus (exemples + fixtures
# corrigées) : conversion DOCX -> PDF sans erreur, pages cohérentes.
set -uo pipefail
source "$(dirname "$0")/env.sh"
cd "$(dirname "$0")/.."

BIN="${PAGETTE_BIN:-$CARGO_TARGET_DIR/release/pagette}"
if [ ! -x "$BIN" ]; then
  echo "Build release…"
  cargo build --release --jobs 2 || exit 1
fi
mkdir -p dist/m3 dist/m3-lo
FAIL=0
check() {
  local desc="$1"; shift
  if "$@" >/dev/null 2>&1; then echo "  OK   $desc"; else echo "  ÉCHEC $desc"; FAIL=1; fi
}

echo "=== 1. Export DOCX des exemples ==="
"$BIN" export examples/exemple-complet.json --to pdf,docx --out dist/m3 > dist/demo-m3-export.json
CODE=$?; echo "exit=$CODE (attendu 0)"
check "export exemple complet" test "$CODE" -eq 0
"$BIN" export examples/rapport-corrige.json --to pdf,docx --out dist/m3 > /dev/null
check "export rapport corrigé" test "$?" -eq 0
ls -l dist/m3

echo "=== 2. Assertions structurelles OOXML ==="
python3 - <<'PY' || FAIL=1
import zipfile

def part(docx, name):
    with zipfile.ZipFile(docx) as z:
        return z.read(name).decode("utf-8")

doc = part("dist/m3/exemple-complet.docx", "word/document.xml")
styles = part("dist/m3/exemple-complet.docx", "word/styles.xml")
settings = part("dist/m3/exemple-complet.docx", "word/settings.xml")
numbering = part("dist/m3/exemple-complet.docx", "word/numbering.xml")
footer = part("dist/m3/exemple-complet.docx", "word/footer1.xml")
checks = {
    "champ TOC natif": 'TOC \\o "1-2" \\h \\z \\u' in doc,
    "entrées PAGEREF": doc.count("PAGEREF _Toc") >= 3,
    "signets des titres": doc.count("<w:bookmarkStart") >= 3,
    "styles TOC 1-4": all(f'w:styleId="TOC{i}"' in styles for i in range(1, 5)),
    "updateFields": "<w:updateFields" in settings,
    "colonnes Word": '<w:cols w:num="2"' in doc,
    "sections continues": '<w:type w:val="continuous"/>' in doc,
    "saut de colonne": '<w:br w:type="column"/>' in doc,
    "en-tête tableau répété": "<w:tblHeader" in doc,
    "fusion colspan": '<w:gridSpan w:val="2"/>' in doc,
    "alt image": 'descr="Bannière bleue de démonstration"' in doc,
    "renvoi interne": "<w:hyperlink w:anchor=" in doc,
    "numérotation": "<w:num " in numbering and "abstractNum" in numbering,
    "champs PAGE/NUMPAGES": "PAGE" in footer and "NUMPAGES" in footer,
}
for name, ok in checks.items():
    print(("  OK   " if ok else "  ÉCHEC ") + name)
    assert ok, name
PY

echo "=== 3. Ouverture réelle LibreOffice (exemples) ==="
if command -v soffice >/dev/null 2>&1; then
  soffice --headless --norestore --convert-to pdf --outdir dist/m3-lo \
    dist/m3/exemple-complet.docx dist/m3/rapport-ventes-2026.docx \
    > dist/demo-m3-soffice.log 2>&1
  CODE=$?; cat dist/demo-m3-soffice.log
  check "conversion soffice exit 0" test "$CODE" -eq 0
  python3 - <<'PY' || FAIL=1
import subprocess

def pages(pdf):
    out = subprocess.run(["pdfinfo", pdf], capture_output=True, text=True).stdout
    return int([l for l in out.splitlines() if l.startswith("Pages:")][0].split()[1])

def text(pdf):
    return subprocess.run(["pdftotext", pdf, "-"], capture_output=True, text=True).stdout

# Pages Typst (audit) vs pages LibreOffice : cohérence, pas identité —
# Word/LO repagine avec ses polices.
for name, typst_pages in [("exemple-complet", 2), ("rapport-ventes-2026", 3)]:
    lo = pages(f"dist/m3-lo/{name}.pdf")
    print(f"  {name} : Typst {typst_pages} pages, LibreOffice {lo} pages")
    assert abs(lo - typst_pages) <= 1, (name, lo, typst_pages)
t = text("dist/m3-lo/exemple-complet.pdf")
for needle in ["Sommaire", "Texte riche et listes", "Première colonne",
               "Seconde colonne", "Tableau fusionné", "Offre groupée"]:
    ok = needle in t
    print(("  OK   texte LO : " if ok else "  ÉCHEC texte LO : ") + needle)
    assert ok, needle
PY
else
  echo "  LibreOffice absent : conversion non vérifiée (voir docs/ETAT.md)"
fi

echo "=== 4. Corpus fixtures corrigées : export + conversion ==="
mkdir -p dist/m3-corpus dist/m3-corpus-lo
COUNT=0
rm -f dist/m3-corpus/*.docx dist/m3-corpus-lo/*.pdf
for fixture in tests/fixtures/diagnostics/*-corrige.json; do
  name=$(basename "$fixture" .json)
  mkdir -p "dist/m3-corpus/$name"
  if "$BIN" export "$fixture" --to docx --out "dist/m3-corpus/$name" > /dev/null 2>&1; then
    # Deux fixtures partagent le même id de document : renommer par fixture
    # pour ne pas écraser un DOCX (et son PDF) sur l'autre.
    mv dist/m3-corpus/"$name"/*.docx "dist/m3-corpus/$name.docx"
    rmdir "dist/m3-corpus/$name"
    COUNT=$((COUNT + 1))
  else
    echo "  ÉCHEC export $fixture"; FAIL=1
  fi
done
echo "  $COUNT fixtures corrigées exportées en DOCX"
check "17 fixtures exportées" test "$COUNT" -eq 17
if command -v soffice >/dev/null 2>&1; then
  soffice --headless --norestore --convert-to pdf --outdir dist/m3-corpus-lo \
    dist/m3-corpus/*.docx > dist/demo-m3-corpus-soffice.log 2>&1
  CODE=$?
  CONVERTED=$(ls dist/m3-corpus-lo/*.pdf 2>/dev/null | wc -l)
  echo "  soffice exit=$CODE, $CONVERTED PDF produits"
  check "conversion corpus complète" test "$CONVERTED" -eq "$COUNT"
fi

if [ "$FAIL" -eq 0 ]; then
  echo "DÉMO M3 : TOUT PASSE"
else
  echo "DÉMO M3 : ÉCHECS (voir ci-dessus)"
fi
exit "$FAIL"
