#!/usr/bin/env bash
# Démo M4.7 : références (notes de bas de page et de fin, légendes
# numérotées figure/tableau/étiquette personnalisée, tables des
# figures et des tableaux, renvois croisés label/text/page/label_page).
# Audit géométrique de l'exemple (score 100, zones de notes mesurées),
# assertions OOXML (footnotes.xml/endnotes.xml natifs, SEQ, REF/PAGEREF),
# conversion LibreOffice (notes en bas de page), diagnostics renvoi
# cassé/table périmée, patches dédiés, égalité CLI/MCP/API.
set -uo pipefail
source "$(dirname "$0")/env.sh"
cd "$(dirname "$0")/.."

BIN="${PAGETTE_BIN:-$CARGO_TARGET_DIR/release/pagette}"
if [ ! -x "$BIN" ]; then
  echo "Build release…"
  cargo build --release --jobs 2 || exit 1
fi
mkdir -p dist/m47 dist/m47-lo dist/m47/assets
cp examples/assets/banniere.png dist/m47/assets/banniere.png
export PAGETTE_BIN="$BIN"
python3 - <<'PY' | tee dist/demo-m47.log
import json, os, subprocess, sys, urllib.request, zipfile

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

example = json.load(open("examples/references.json"))

print("=== 1. Audit, géométrie et zones de notes de l'exemple références ===")
code, audit = cli("audit", "examples/references.json")
print(f"  audit exit={code} score={audit['score']} pages={audit['pages']} "
      f"diagnostics={len(audit['diagnostics'])}")
check("exemple références score 100, zéro diagnostic, 2 pages",
      code == 0 and audit["score"] == 100 and audit["diagnostics"] == []
      and audit["pages"] == 2)
code, inspect = cli("inspect", "examples/references.json")
notes = inspect["notes"]
check("4 zones de notes de bas de page mesurées en bas de page",
      len(notes) == 4 and all(n["bbox_mm"]["y"] > 230 for n in notes))
check("note de cellule mesurée page 2",
      any(n["block"] == "tab-details" and n["page"] == 2 for n in notes))
frags = {b["id"]: b["fragments"][0] for b in inspect["blocks"] if b["fragments"]}
check("tables des figures/tableaux et notes de fin mesurées",
      all(k in frags for k in ["table-figures", "table-tableaux", "notes-fin"]))

print("=== 2. Export PDF/DOCX et assertions OOXML ===")
code, export = cli("export", "examples/references.json",
                   "--to", "pdf,docx", "--out", "dist/m47")
check("export pdf+docx", code == 0 and len(export["files"]) == 2)
pdf_text = subprocess.run(["pdftotext", "-layout", "dist/m47/references.pdf", "-"],
                          capture_output=True, text=True).stdout
for desc, needle in [
    ("PDF : Figure 1 et Schéma 1 numérotés",
     "Figure 1 —" in pdf_text and "Schéma 1 —" in pdf_text),
    ("PDF : Tableau 1 et Tableau 2 numérotés",
     "Tableau 1 —" in pdf_text and "Tableau 2 —" in pdf_text),
    ("PDF : tables des figures et des tableaux",
     "Table des figures" in pdf_text and "Table des tableaux" in pdf_text),
    ("PDF : renvoi label_page résolu",
     "Tableau 1, page 1" in pdf_text and "Figure 1, page 1" in pdf_text),
    ("PDF : note de bas de page en bas de page",
     "Note de bas de page réelle" in pdf_text),
    ("PDF : notes de fin i et ii",
     "Notes de fin" in pdf_text and "Seconde note de fin" in pdf_text),
]:
    check(desc, needle)
with zipfile.ZipFile("dist/m47/references.docx") as z:
    names = z.namelist()
    doc = z.read("word/document.xml").decode("utf-8")
    footnotes = z.read("word/footnotes.xml").decode("utf-8")
    endnotes = z.read("word/endnotes.xml").decode("utf-8")
    styles = z.read("word/styles.xml").decode("utf-8")
    rels = z.read("word/_rels/document.xml.rels").decode("utf-8")
    types = z.read("[Content_Types].xml").decode("utf-8")
for desc, needle in [
    ("footnotes.xml et endnotes.xml natifs présents",
     "word/footnotes.xml" in names and "word/endnotes.xml" in names),
    ("séparateurs Word et styles de notes",
     'w:type="separator"' in footnotes
     and '<w:pStyle w:val="FootnoteText"/>' in footnotes
     and "<w:footnoteRef/>" in footnotes
     and "<w:endnoteRef/>" in endnotes),
    ("références de notes dans le corps (4 + 2)",
     doc.count("<w:footnoteReference") == 4
     and doc.count("<w:endnoteReference") == 2),
    ("footnotePr/endnotePr de section (lowerRoman)",
     "<w:footnotePr>" in doc and "<w:endnotePr>" in doc
     and 'w:val="lowerRoman"' in doc),
    ("champs SEQ Figure/Tableau/Schema",
     all(f"SEQ {n} \\* ARABIC" in doc for n in ["Figure", "Tableau", "Schema"])),
    ("champs REF et PAGEREF des renvois",
     "REF _Ref" in doc and "PAGEREF _Toc" in doc),
    ("tables natives TOC \\c Figure/Tableau, style TableofFigures",
     'TOC \\c "Figure"' in doc and 'TOC \\c "Tableau"' in doc
     and '<w:pStyle w:val="TableofFigures"/>' in doc),
    ("style Caption sur les légendes",
     doc.count('<w:pStyle w:val="Caption"/>') == 4),
    ("styles de notes définis",
     all(f'w:styleId="{s}"' in styles for s in
         ["FootnoteText", "FootnoteReference", "EndnoteText",
          "EndnoteReference", "TableofFigures"])),
    ("relations et types de contenu des notes déclarés",
     "relationships/footnotes" in rels and "relationships/endnotes" in rels
     and "/word/footnotes.xml" in types and "/word/endnotes.xml" in types),
    ("aucune couleur OOXML avec #", 'w:val="#' not in doc),
]:
    check(desc, needle)

print("=== 3. Diagnostics renvoi cassé et table périmée ===")
defective = {
    "schema": "pagette/0.1", "id": "m47-defectueux",
    "metadata": {"title": "Défauts M4.7", "lang": "fr"},
    "sections": [{"id": "main", "blocks": [
        {"id": "p", "type": "paragraph", "runs": [
            {"text": "Renvoi "},
            {"text": "", "cross_ref": {"target": "absent", "kind": "label"}},
            {"text": " et "},
            {"text": "", "cross_ref": {"target": "img", "kind": "label"}},
            {"text": "."}]},
        {"id": "img", "type": "image", "src": "assets/banniere.png",
         "alt": "bannière", "caption": "Libre, non numérotée.",
         "width_mm": 60},
        {"id": "tf", "type": "caption_list", "kind": "figures",
         "entries": [{"block": "img", "title": "Figure 1 — Libre", "page": 1}]},
    ]}],
}
json.dump(defective, open("dist/m47/defectueux.json", "w"))
code, audit = cli("audit", "dist/m47/defectueux.json")
reasons = {d["measure"].get("reason") for d in audit["diagnostics"]
           if d["code"] == "LINK_BROKEN"}
print(f"  diagnostics : {sorted(d['code'] for d in audit['diagnostics'])} "
      f"score={audit['score']}")
check("LINK_BROKEN cible absente et cible non numérotée",
      reasons == {"cross_ref_target_missing", "cross_ref_target_not_numbered"})
check("TOC_STALE table des figures périmée",
      any(d["code"] == "TOC_STALE"
          and d["measure"].get("list_kind") == "figures"
          for d in audit["diagnostics"]))

print("=== 4. Patches références M4.7 ===")
patch = {"operations": [
    {"op": "set_caption", "block": "tab-ventes",
     "format": {"caption_position": "below"}},
    {"op": "set_note", "block": "para-fin", "run": 0,
     "kind": "footnote", "note": {"text": "Note ajoutée par patch."}},
    {"op": "set_cross_ref", "block": "para-fin", "run": 2,
     "cross_ref": {"target": "tab-ventes", "kind": "label"}},
]}
json.dump(patch, open("dist/m47/patch.json", "w"))
code, payload = cli("apply", "examples/references.json", "dist/m47/patch.json",
                    "--out", "dist/m47/references-patche.json")
check("apply patches M4.7", code == 0)
code, audit = cli("audit", "dist/m47/references-patche.json")
check("document patché toujours score 100", code == 0 and audit["score"] == 100)

print("=== 5. Égalité CLI / MCP / API ===")
def core(payload):
    return {k: payload[k] for k in ("diagnostics", "score", "pages")}
code, cli_audit = cli("audit", "examples/references.json")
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
                           "clientInfo": {"name": "demo-m47", "version": "0"}})
mcp.stdin.write(json.dumps({"jsonrpc": "2.0",
                            "method": "notifications/initialized"}) + "\n")
mcp.stdin.flush()
result = mcp_request("tools/call", {"name": "document_audit",
                                    "arguments": {"document": example}})
check("MCP audit références == CLI",
      core(result["structuredContent"]) == core(cli_audit))
resources = mcp_request("resources/list", {})
uris = [r["uri"] for r in resources["resources"]]
check("ressource MCP références listée",
      "pagette://examples/references" in uris)
resource = mcp_request("resources/read",
                       {"uri": "pagette://examples/references"})
check("ressource MCP références lisible",
      "fig-banniere" in resource["contents"][0]["text"])
mcp.stdin.close()
mcp.wait(timeout=10)

env = dict(os.environ, PAGETTE_API_TOKEN="demo-m47-token")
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
request.add_header("Authorization", "Bearer demo-m47-token")
request.add_header("Content-Type", "application/json")
with urllib.request.urlopen(request, timeout=10) as response:
    status, payload = response.status, json.loads(response.read())
check("API audit références 200 == CLI",
      status == 200 and core(payload) == core(cli_audit))
api.terminate()
api.wait(timeout=10)

sys.exit(FAIL)
PY
CODE=${PIPESTATUS[0]}
FAIL=$CODE

echo "=== 6. Ouverture réelle LibreOffice ==="
if command -v soffice >/dev/null 2>&1; then
  rm -f dist/m47-lo/references.pdf
  soffice --headless --norestore --convert-to pdf --outdir dist/m47-lo \
    dist/m47/references.docx > dist/demo-m47-soffice.log 2>&1
  CODE=$?
  cat dist/demo-m47-soffice.log
  if [ "$CODE" -eq 0 ] && [ -f dist/m47-lo/references.pdf ]; then
    PAGES=$(pdfinfo dist/m47-lo/references.pdf | awk '/^Pages:/ {print $2}')
    echo "  LibreOffice : $PAGES page(s), Typst : 2 pages (police substituée, notes de fin en page dédiée)"
    TEXT=$(pdftotext -layout dist/m47-lo/references.pdf -)
    PAGE1=$(pdftotext -layout -f 1 -l 1 dist/m47-lo/references.pdf -)
    if echo "$PAGE1" | grep -q "Note de bas de page réelle" \
       && echo "$TEXT" | grep -q "Figure 1" \
       && echo "$TEXT" | grep -q "Tableau 1, page" \
       && echo "$TEXT" | grep -q "Note de fin regroupée" \
       && echo "$TEXT" | grep -q "Note ancrée dans une cellule"; then
      echo "  OK   conversion LibreOffice, notes en bas de page, renvois résolus"
    else
      echo "  ÉCHEC texte LibreOffice"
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
  echo "DÉMO M4.7 : TOUT PASSE"
else
  echo "DÉMO M4.7 : ÉCHECS (voir ci-dessus)"
fi
exit "$FAIL"
