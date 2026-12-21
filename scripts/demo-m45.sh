#!/usr/bin/env bash
# Démo M4.5 : typographie fine (alignements, interligne, espaces,
# retraits, tabulations, souligné/barré/surlignage/petites capitales,
# couleur/taille/police par run). Audit géométrique de l'exemple
# typographie (score 100), assertions OOXML, conversion LibreOffice,
# diagnostics contraste/police de run, patches dédiés, égalité
# CLI/MCP/API sur le même document.
set -uo pipefail
source "$(dirname "$0")/env.sh"
cd "$(dirname "$0")/.."

BIN="${PAGETTE_BIN:-$CARGO_TARGET_DIR/release/pagette}"
if [ ! -x "$BIN" ]; then
  echo "Build release…"
  cargo build --release --jobs 2 || exit 1
fi
mkdir -p dist/m45 dist/m45-lo
export PAGETTE_BIN="$BIN"
python3 - <<'PY' | tee dist/demo-m45.log
import json, os, subprocess, sys, urllib.request, urllib.error, zipfile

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

typo = json.load(open("examples/typographie.json"))

print("=== 1. Audit et géométrie de l'exemple typographie ===")
code, audit = cli("audit", "examples/typographie.json")
print(f"  audit exit={code} score={audit['score']} pages={audit['pages']} "
      f"diagnostics={len(audit['diagnostics'])}")
check("exemple typographie score 100, zéro diagnostic",
      code == 0 and audit["score"] == 100 and audit["diagnostics"] == [])
code, inspect = cli("inspect", "examples/typographie.json")
bbox = {b["id"]: b["fragments"][0]["bbox_mm"] for b in inspect["blocks"]}
check("retrait gauche 12 mm mesuré (x=30)", abs(bbox["gauche"]["x"] - 30) < 0.6)
centre = bbox["centre"]
check("centré sur la page (105 mm)",
      abs(centre["x"] + centre["width"] / 2 - 105) < 0.6)
check("retrait suspendu : première ligne à 24 mm",
      abs(bbox["suspendu"]["x"] - 24) < 0.6)
check("taquet droit + points de conduite : largeur 150 mm",
      abs(bbox["tab-sommaire"]["width"] - 150) < 0.6)
check("taquet décimal : virgules alignées (largeurs égales)",
      abs(bbox["tab-decimal-1"]["width"] - bbox["tab-decimal-2"]["width"]) < 0.3)

print("=== 2. Export PDF/DOCX et assertions OOXML ===")
code, export = cli("export", "examples/typographie.json",
                   "--to", "pdf,docx", "--out", "dist/m45")
check("export pdf+docx", code == 0 and len(export["files"]) == 2)
with zipfile.ZipFile("dist/m45/typographie.docx") as z:
    doc = z.read("word/document.xml").decode("utf-8")
for desc, needle in [
    ("jc both/left/center/right", all(
        f'<w:jc w:val="{jc}"/>' in doc for jc in ["both", "left", "center", "right"])),
    ("interligne 1,5 (line=360 auto)", 'w:line="360" w:lineRule="auto"' in doc),
    ("espaces avant/après", 'w:before="' in doc and 'w:after="' in doc),
    ("retraits ind/firstLine/hanging",
     "<w:ind " in doc and "w:firstLine=" in doc and "w:hanging=" in doc),
    ("taquets tabs right+dot / center / decimal",
     'w:val="right" w:leader="dot"' in doc and 'w:val="center"' in doc
     and 'w:val="decimal"' in doc),
    ("tabulations <w:tab/>", doc.count("<w:tab/>") >= 5),
    ("souligné/barré/petites capitales",
     '<w:u w:val="single"/>' in doc and "<w:strike/>" in doc
     and "<w:smallCaps/>" in doc),
    ("couleur/taille/police/surlignage de run",
     'w:color w:val="1A4D99"' in doc and '<w:sz w:val="26"/>' in doc
     and "DejaVu Sans Mono" in doc and 'w:fill="FFF3B0"' in doc),
]:
    check(desc, needle)

print("=== 3. Diagnostics contraste et police de run ===")
defective = {
    "schema": "pagette/0.1", "id": "typo-defectueux",
    "metadata": {"title": "Défauts typographie", "lang": "fr"},
    "sections": [{"id": "main", "blocks": [
        {"id": "pale", "type": "paragraph",
         "runs": [{"text": "Trop pâle", "color": "#bbbbbb"}]},
        {"id": "police", "type": "paragraph",
         "runs": [{"text": "Police absente", "font": "Police Inexistante XYZ"}]},
    ]}],
}
json.dump(defective, open("dist/m45/defectueux.json", "w"))
code, audit = cli("audit", "dist/m45/defectueux.json")
codes = {(d["code"], d["block"]) for d in audit["diagnostics"]}
print(f"  diagnostics : {sorted(codes)} score={audit['score']}")
check("CONTRAST_TOO_LOW localisé au bloc pale",
      ("CONTRAST_TOO_LOW", "pale") in codes)
check("FONT_MISSING localisé au bloc police",
      ("FONT_MISSING", "police") in codes)

print("=== 4. Patches set_paragraph_format / set_run_format ===")
patch = {"operations": [
    {"op": "set_paragraph_format", "block": "gauche",
     "format": {"align": "justify", "line_spacing": 1.15}},
    {"op": "set_run_format", "block": "gauche", "run": 0,
     "format": {"underline": True, "color": "#17603a"}},
]}
json.dump(patch, open("dist/m45/patch.json", "w"))
code, payload = cli("apply", "examples/typographie.json", "dist/m45/patch.json",
                    "--out", "dist/m45/typographie-patchee.json")
check("apply patches M4.5", code == 0)
code, audit = cli("audit", "dist/m45/typographie-patchee.json")
check("document patché toujours score 100", code == 0 and audit["score"] == 100)

print("=== 5. Égalité CLI / MCP / API ===")
def core(payload):
    return {k: payload[k] for k in ("diagnostics", "score", "pages")}
code, cli_audit = cli("audit", "examples/typographie.json")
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
                           "clientInfo": {"name": "demo-m45", "version": "0"}})
mcp.stdin.write(json.dumps({"jsonrpc": "2.0",
                            "method": "notifications/initialized"}) + "\n")
mcp.stdin.flush()
result = mcp_request("tools/call", {"name": "document_audit",
                                    "arguments": {"document": typo}})
check("MCP audit typographie == CLI",
      core(result["structuredContent"]) == core(cli_audit))
mcp.stdin.close()
mcp.wait(timeout=10)

env = dict(os.environ, PAGETTE_API_TOKEN="demo-m45-token")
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
    data=json.dumps({"document": typo}).encode(), method="POST")
request.add_header("Authorization", "Bearer demo-m45-token")
request.add_header("Content-Type", "application/json")
with urllib.request.urlopen(request, timeout=10) as response:
    status, payload = response.status, json.loads(response.read())
check("API audit typographie 200 == CLI",
      status == 200 and core(payload) == core(cli_audit))
api.terminate()
api.wait(timeout=10)

sys.exit(FAIL)
PY
CODE=${PIPESTATUS[0]}
FAIL=$CODE

echo "=== 6. Ouverture réelle LibreOffice ==="
if command -v soffice >/dev/null 2>&1; then
  rm -f dist/m45-lo/typographie.pdf
  soffice --headless --norestore --convert-to pdf --outdir dist/m45-lo \
    dist/m45/typographie.docx > dist/demo-m45-soffice.log 2>&1
  CODE=$?
  cat dist/demo-m45-soffice.log
  if [ "$CODE" -eq 0 ] && [ -f dist/m45-lo/typographie.pdf ]; then
    PAGES=$(pdfinfo dist/m45-lo/typographie.pdf | awk '/^Pages:/ {print $2}')
    echo "  LibreOffice : $PAGES page(s), Typst : 1 page"
    if [ "$PAGES" = "1" ] && pdftotext dist/m45-lo/typographie.pdf - | grep -q "Chapitre premier"; then
      echo "  OK   conversion LibreOffice, texte présent"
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
  echo "DÉMO M4.5 : TOUT PASSE"
else
  echo "DÉMO M4.5 : ÉCHECS (voir ci-dessus)"
fi
exit "$FAIL"
