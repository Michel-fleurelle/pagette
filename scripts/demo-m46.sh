#!/usr/bin/env bash
# Démo M4.6 : listes et tableaux pro (formats de numérotation, départ
# et reprise, multi-niveaux, listes à cocher, styles de tableau,
# bordures/fonds de cellule, alignement vertical, ligne de titre,
# zébrage, ligne de total, contenu riche en cellule). Audit
# géométrique de l'exemple (score 100), assertions OOXML, conversion
# LibreOffice, diagnostics fond explicite/débordement imbriqué,
# patches dédiés, égalité CLI/MCP/API sur le même document.
set -uo pipefail
source "$(dirname "$0")/env.sh"
cd "$(dirname "$0")/.."

BIN="${PAGETTE_BIN:-$CARGO_TARGET_DIR/release/pagette}"
if [ ! -x "$BIN" ]; then
  echo "Build release…"
  cargo build --release --jobs 2 || exit 1
fi
mkdir -p dist/m46 dist/m46-lo dist/m46/assets
cp examples/assets/banniere.png dist/m46/assets/banniere.png
export PAGETTE_BIN="$BIN"
python3 - <<'PY' | tee dist/demo-m46.log
import json, os, re, subprocess, sys, urllib.request, zipfile

BIN = os.environ["PAGETTE_BIN"]
FAIL = 0
def check(desc, cond):
    global FAIL
    print(("  OK   " if cond else "  ÉCHEC ") + desc)
    if not cond:
        FAIL = 1

def cli(*args):
    result = subprocess.run([BIN, *args], capture_output=True, text=True)
    return result.returncode, json.loads(result.stdout)

example = json.load(open("examples/listes-tableaux.json"))

print("=== 1. Audit et géométrie de l'exemple listes-tableaux ===")
code, audit = cli("audit", "examples/listes-tableaux.json")
print(f"  audit exit={code} score={audit['score']} pages={audit['pages']} "
      f"diagnostics={len(audit['diagnostics'])}")
check("exemple listes-tableaux score 100, zéro diagnostic, 2 pages",
      code == 0 and audit["score"] == 100 and audit["diagnostics"] == []
      and audit["pages"] == 2)
code, inspect = cli("inspect", "examples/listes-tableaux.json")
frags = {b["id"]: b["fragments"][0] for b in inspect["blocks"]}
table = frags["tableau-principal"]["bbox_mm"]
inner = frags["cellule-livrables"]
check("liste en cellule mesurée dans l'emprise du tableau",
      inner["page"] == frags["tableau-principal"]["page"]
      and inner["bbox_mm"]["x"] >= table["x"] - 1
      and inner["bbox_mm"]["x"] + inner["bbox_mm"]["width"]
          <= table["x"] + table["width"] + 1)
check("image et tableau imbriqué mesurés comme blocs",
      "cellule-image" in frags and "tableau-imbrique" in frags)

print("=== 2. Export PDF/DOCX et assertions OOXML ===")
code, export = cli("export", "examples/listes-tableaux.json",
                   "--to", "pdf,docx", "--out", "dist/m46")
check("export pdf+docx", code == 0 and len(export["files"]) == 2)
pdf_text = subprocess.run(["pdftotext", "-layout", "dist/m46/listes-tableaux.pdf", "-"],
                          capture_output=True, text=True).stdout
for desc, needle in [
    ("PDF : format a)", "a)" in pdf_text),
    ("PDF : départ à 4 et reprise à 7", "4." in pdf_text and "7." in pdf_text),
    ("PDF : multi-niveaux 1.a)", "1.a)" in pdf_text),
    ("PDF : romains I. II. III.",
     all(n in pdf_text for n in ["I.", "II.", "III."])),
    ("PDF : cases ☑ et ☐", "☑" in pdf_text and "☐" in pdf_text),
]:
    check(desc, needle)
with zipfile.ZipFile("dist/m46/listes-tableaux.docx") as z:
    doc = z.read("word/document.xml").decode("utf-8")
    numbering = z.read("word/numbering.xml").decode("utf-8")
    styles = z.read("word/styles.xml").decode("utf-8")
for desc, needle in [
    ("numbering : lowerLetter/upperRoman/decimal",
     all(f'<w:numFmt w:val="{fmt}"/>' in numbering
         for fmt in ["lowerLetter", "upperRoman", "decimal"])),
    ("numbering : lvlText %1) et multi-niveaux %1.%2)",
     '<w:lvlText w:val="%1)"/>' in numbering
     and '<w:lvlText w:val="%1.%2)"/>' in numbering),
    ("numbering : startOverride 4",
     '<w:startOverride w:val="4"/>' in numbering),
    ("numbering : cases ☑/☐ en Segoe UI Symbol",
     '<w:lvlText w:val="☑"/>' in numbering
     and '<w:lvlText w:val="☐"/>' in numbering
     and "Segoe UI Symbol" in numbering),
    ("tblStyle banded/minimal/plain",
     all(f'<w:tblStyle w:val="{s}"/>' in doc
         for s in ["PagetteBanded", "PagetteMinimal", "PagettePlain"])),
    ("styles prédéfinis définis (firstRow/band1Horz/lastRow)",
     all(f'w:styleId="{s}"' in styles
         for s in ["PagetteBanded", "PagetteMinimal", "PagettePlain"])
     and '<w:tblStylePr w:type="band1Horz">' in styles),
    ("tblLook firstRow/lastRow, en-tête répété",
     'w:firstRow="1"' in doc and 'w:lastRow="1"' in doc
     and '<w:tblHeader w:val="true"/>' in doc),
    ("tcBorders dashed/dotted, fonds shd",
     "<w:tcBorders>" in doc and 'w:val="dashed"' in doc
     and 'w:val="dotted"' in doc and 'w:fill="FFF3B0"' in doc
     and 'w:fill="EEF3FA"' in doc),
    ("vAlign center/bottom",
     '<w:vAlign w:val="center"/>' in doc
     and '<w:vAlign w:val="bottom"/>' in doc),
    ("tableau imbriqué et liste en cellule",
     doc.count("<w:tbl>") >= 4 and "Maquette des écrans principaux." in doc),
    ("aucune couleur OOXML avec #", 'w:val="#' not in doc),
]:
    check(desc, needle)

def num_id_of(text):
    pos = doc.find(f">{text}<")
    before = doc[:pos]
    match = list(re.finditer(r'<w:numId w:val="(\d+)"/>', before))
    return match[-1].group(1) if match else None

check("reprise DOCX : même numId que la liste de départ",
      num_id_of("Étape quatre : la numérotation démarre au numéro demandé.")
      == num_id_of("Étape sept, reprise automatique."))
check("cases DOCX : instances cochée/décochée distinctes",
      num_id_of("Modèle et schéma JSON à jour.")
      != num_id_of("Export DOCX ouvert dans LibreOffice."))

print("=== 3. Diagnostics fond explicite et débordement imbriqué ===")
defective = {
    "schema": "pagette/0.1", "id": "m46-defectueux",
    "metadata": {"title": "Défauts M4.6", "lang": "fr"},
    "sections": [{"id": "main", "blocks": [
        {"id": "tab", "type": "table",
         "columns": [{"width": "50mm"}, {"width": "1fr"}],
         "rows": [[
             {"blocks": [{"id": "imbrique", "type": "table",
                          "columns": [{"width": "40mm"}, {"width": "40mm"}],
                          "rows": [["a", "b"]]}]},
             {"text": "illisible", "background": "#1c2430"},
         ]]},
    ]}],
}
json.dump(defective, open("dist/m46/defectueux.json", "w"))
code, audit = cli("audit", "dist/m46/defectueux.json")
codes = {(d["code"], d["block"]) for d in audit["diagnostics"]}
print(f"  diagnostics : {sorted(codes)} score={audit['score']}")
check("TABLE_OVERFLOW_X localisé au tableau imbriqué",
      ("TABLE_OVERFLOW_X", "imbrique") in codes)
check("CONTRAST_TOO_LOW sur fond de cellule explicite",
      ("CONTRAST_TOO_LOW", "tab") in codes
      and any(d["measure"].get("pair") == "cell_background"
              for d in audit["diagnostics"]))

print("=== 4. Patches listes/tableaux M4.6 ===")
patch = {"operations": [
    {"op": "set_list_format", "block": "liste-alpha",
     "format": {"numbering": "upper_alpha"}},
    {"op": "set_table_format", "block": "tableau-principal",
     "format": {"style": "grid", "banded_rows": False}},
    {"op": "set_cell_format", "block": "tableau-principal",
     "row": 0, "cell": 0, "format": {"background": "#eef3fa"}},
    {"op": "set_list_item_checked", "block": "liste-cocher",
     "item": [3], "checked": True},
]}
json.dump(patch, open("dist/m46/patch.json", "w"))
code, payload = cli("apply", "examples/listes-tableaux.json", "dist/m46/patch.json",
                    "--out", "dist/m46/listes-tableaux-patche.json")
check("apply patches M4.6", code == 0)
code, audit = cli("audit", "dist/m46/listes-tableaux-patche.json")
check("document patché toujours score 100", code == 0 and audit["score"] == 100)

print("=== 5. Égalité CLI / MCP / API ===")
def core(payload):
    return {k: payload[k] for k in ("diagnostics", "score", "pages")}
code, cli_audit = cli("audit", "examples/listes-tableaux.json")
mcp = subprocess.Popen([BIN, "mcp", "--root", "examples"],
                       stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
next_id = 0
def mcp_request(method, params):
    global next_id
    next_id += 1
    mcp.stdin.write(json.dumps({"jsonrpc": "2.0", "id": next_id,
                                "method": method, "params": params}) + "\n")
    mcp.stdin.flush()
    while True:
        line = mcp.stdout.readline()
        assert line, "serveur MCP fermé"
        message = json.loads(line)
        if message.get("id") == next_id:
            return message["result"]
mcp_request("initialize", {"protocolVersion": "2025-03-26", "capabilities": {},
                           "clientInfo": {"name": "demo-m46", "version": "0"}})
mcp.stdin.write(json.dumps({"jsonrpc": "2.0",
                            "method": "notifications/initialized"}) + "\n")
mcp.stdin.flush()
result = mcp_request("tools/call", {"name": "document_audit",
                                    "arguments": {"document": example}})
check("MCP audit listes-tableaux == CLI",
      core(result["structuredContent"]) == core(cli_audit))
resources = mcp_request("resources/list", {})
uris = [r["uri"] for r in resources["resources"]]
check("ressource MCP listes-tableaux listée",
      "pagette://examples/listes-tableaux" in uris)
resource = mcp_request("resources/read",
                       {"uri": "pagette://examples/listes-tableaux"})
check("ressource MCP listes-tableaux lisible",
      "liste-alpha" in resource["contents"][0]["text"])
mcp.stdin.close()
mcp.wait(timeout=10)

env = dict(os.environ, PAGETTE_API_TOKEN="demo-m46-token")
api = subprocess.Popen([BIN, "serve", "--host", "127.0.0.1", "--port", "0",
                        "--root", "examples"],
                       env=env, stdout=subprocess.DEVNULL,
                       stderr=subprocess.PIPE, text=True)
addr = None
while True:
    line = api.stderr.readline()
    assert line, "serveur API fermé au démarrage"
    if "http://" in line:
        addr = line.split("http://")[1].split()[0]
        break
import threading
threading.Thread(target=lambda: [None for _ in api.stderr], daemon=True).start()
request = urllib.request.Request(
    f"http://{addr}/v1/audit",
    data=json.dumps({"document": example}).encode(), method="POST")
request.add_header("Authorization", "Bearer demo-m46-token")
request.add_header("Content-Type", "application/json")
with urllib.request.urlopen(request, timeout=10) as response:
    status, payload = response.status, json.loads(response.read())
check("API audit listes-tableaux 200 == CLI",
      status == 200 and core(payload) == core(cli_audit))
api.terminate()
api.wait(timeout=10)

sys.exit(FAIL)
PY
CODE=${PIPESTATUS[0]}
FAIL=$CODE

echo "=== 6. Ouverture réelle LibreOffice ==="
if command -v soffice >/dev/null 2>&1; then
  rm -f dist/m46-lo/listes-tableaux.pdf
  soffice --headless --norestore --convert-to pdf --outdir dist/m46-lo \
    dist/m46/listes-tableaux.docx > dist/demo-m46-soffice.log 2>&1
  CODE=$?
  cat dist/demo-m46-soffice.log
  if [ "$CODE" -eq 0 ] && [ -f dist/m46-lo/listes-tableaux.pdf ]; then
    PAGES=$(pdfinfo dist/m46-lo/listes-tableaux.pdf | awk '/^Pages:/ {print $2}')
    echo "  LibreOffice : $PAGES page(s), Typst : 2 pages"
    TEXT=$(pdftotext -layout dist/m46-lo/listes-tableaux.pdf -)
    if [ "$PAGES" = "2" ] \
       && echo "$TEXT" | grep -q "Étape sept" \
       && echo "$TEXT" | grep -q "☑" \
       && echo "$TEXT" | grep -q "☐" \
       && echo "$TEXT" | grep -q "Total"; then
      echo "  OK   conversion LibreOffice, reprise et cases présentes"
    else
      echo "  ÉCHEC pagination ou texte LibreOffice"
      FAIL=1
    fi
  else
    echo "  ÉCHEC conversion LibreOffice"
    FAIL=1
  fi
else
  echo "  LibreOffice absent : conversion non vérifiée (voir docs/ETAT.md)"
fi

if [ "$FAIL" -eq 0 ]; then
  echo "DÉMO M4.6 : TOUT PASSE"
else
  echo "DÉMO M4.6 : ÉCHECS (voir ci-dessus)"
fi
exit "$FAIL"
