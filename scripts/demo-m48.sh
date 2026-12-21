#!/usr/bin/env bash
# Démo M4.8 : champs, variables et publipostage (variables typées et
# calculées, placeholders {{nom}}, champs page/date/titre/variable/
# merge_field/if, condition de bloc, fusion JSON/CSV separate/combined
# gardée par enregistrement, limites, égalité CLI/MCP/API, LibreOffice).
set -uo pipefail
source "$(dirname "$0")/env.sh"
cd "$(dirname "$0")/.."

BIN="${PAGETTE_BIN:-$CARGO_TARGET_DIR/release/pagette}"
if [ ! -x "$BIN" ]; then
  echo "Build release…"
  cargo build --release --jobs 2 || exit 1
fi
mkdir -p dist/m48 dist/m48-lo dist/m48-fusion dist/m48-combine dist/m48-defectueux
export PAGETTE_BIN="$BIN"
python3 - <<'PY' | tee dist/demo-m48.log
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

def pdf_text(path):
    # Normalisation d'extraction : retours à la ligne, césures douces
    # et apostrophe typographique ne doivent pas masquer le contenu.
    text = subprocess.run(["pdftotext", "-layout", path, "-"],
                          capture_output=True, text=True).stdout
    text = re.sub(r"\u00ad\s*", "", text).replace("’", "'")
    return " ".join(text.split())

example = json.load(open("examples/publipostage.json"))
records = json.load(open("examples/publipostage-enregistrements.json"))

print("=== 1. Audit et export du modèle publipostage ===")
code, audit = cli("audit", "examples/publipostage.json")
print(f"  audit exit={code} score={audit['score']} pages={audit['pages']} "
      f"diagnostics={len(audit['diagnostics'])}")
check("exemple publipostage score 100, zéro diagnostic",
      code == 0 and audit["score"] == 100 and audit["diagnostics"] == [])
code, inspect = cli("inspect", "examples/publipostage.json")
check("inspect : 12 variables déclarées, aucune erreur de champ",
      len(inspect["variables"]) == 12 and inspect["field_issues"] == [])
code, export = cli("export", "examples/publipostage.json",
                   "--to", "pdf,docx", "--out", "dist/m48")
check("export pdf+docx du modèle", code == 0 and len(export["files"]) == 2)
text = pdf_text("dist/m48/publipostage.pdf")
for desc, needle in [
    ("PDF : client, formule et ville résolus",
     "Aïcha Bello" in text and "formule Pro" in text and "Cotonou" in text),
    ("PDF : total et total net calculés (45 000 / 40 500 FCFA)",
     "45 000 FCFA" in text and "40 500 FCFA" in text),
    ("PDF : date longue et date courte localisées",
     "jeudi 24 décembre 2026" in text and "24/12/2026" in text),
    ("PDF : aucun placeholder silencieux", "{{" not in text),
    ("PDF : bloc conditionnel faux retiré", "gros volume" not in text),
]:
    check(desc, needle)
with zipfile.ZipFile("dist/m48/publipostage.docx") as z:
    doc = z.read("word/document.xml").decode("utf-8")
    settings = z.read("word/settings.xml").decode("utf-8")
    header = z.read("word/header1.xml").decode("utf-8")
for desc, needle in [
    ("DOCX : champs natifs DATE/TIME/TITLE/AUTHOR/PAGE/NUMPAGES",
     all(f" {name} " in doc or f" {name} \\" in doc
         for name in ["DATE", "TIME", "TITLE", "AUTHOR", "PAGE", "NUMPAGES"])),
    ("DOCX : DOCVARIABLE et MERGEFIELD natifs",
     "DOCVARIABLE formule" in doc and "MERGEFIELD ville" in doc),
    ("DOCX : champ IF natif", 'IF "true" = "true"' in doc),
    ("DOCX : docVars dans settings.xml, calculées comprises",
     "<w:docVars>" in settings and 'w:name="total_net"' in settings),
    ("DOCX : aucun placeholder, en-tête substitué",
     "{{" not in doc and "Aïcha Bello" in header),
]:
    check(desc, needle)

print("=== 2. Fusion JSON separate : 3 documents audités et exportés ===")
code, merge = cli("merge", "examples/publipostage.json",
                  "examples/publipostage-enregistrements.json",
                  "--to", "pdf,docx,json", "--out", "dist/m48-fusion",
                  "--now", "2026-12-20T14:30:00")
print(f"  merge exit={code} ok={merge['records_ok']}/{merge['records_total']} "
      f"exportés={merge['records_exported']}")
check("fusion JSON : 3/3 ok et exportés, scores 100",
      code == 0 and merge["records_ok"] == 3 and merge["records_exported"] == 3
      and all(r["score"] == 100 and len(r["files"]) == 3 for r in merge["records"]))
marc = pdf_text("dist/m48-fusion/publipostage-marc-dossou.pdf")
check("PDF Marc : total net 204 000 FCFA et bloc gros volume présent",
      "204 000 FCFA" in marc and "gros volume" in marc)
sara = pdf_text("dist/m48-fusion/publipostage-sara-n-diaye.pdf")
check("PDF Sara : en attente de confirmation, bloc confirmé retiré",
      "en attente de confirmation" in sara
      and "Présentez cette confirmation" not in sara)
merged_json = json.load(open("dist/m48-fusion/publipostage-aicha-bello.json"))
code, audit = cli("audit", "dist/m48-fusion/publipostage-aicha-bello.json")
check("document fusionné JSON ré-audité à 100",
      code == 0 and audit["score"] == 100 and "{{" not in json.dumps(merged_json))

print("=== 3. Fusion CSV combined : un document multi-sections ===")
code, merge = cli("merge", "examples/publipostage.json",
                  "examples/publipostage-enregistrements.csv",
                  "--mode", "combined", "--to", "pdf,docx,json",
                  "--out", "dist/m48-combine", "--now", "2026-12-20T14:30:00")
combined = merge["combined"]
print(f"  merge exit={code} inclus={merge['records_included']} "
      f"pages={combined['pages']} score={combined['score']}")
check("fusion CSV combined : 3 inclus, combiné exporté score 100",
      code == 0 and merge["records_included"] == 3
      and combined["exported"] and combined["score"] == 100
      and combined["pages"] >= 3)
text = pdf_text("dist/m48-combine/publipostage-fusion.pdf")
check("PDF combiné : les trois destinataires, montants CSV fr convertis",
      all(name in text for name in ["Aïcha Bello", "Marc Dossou", "Sara N'Diaye"])
      and "204 000 FCFA" in text and "{{" not in text)

print("=== 4. Enregistrements défectueux : gardés un par un ===")
defective = [
    records[0],
    {"id": "sans-client", "quantite": 2, "prix_unitaire": 10000,
     "date_evenement": "2027-01-10"},
    {"id": "mauvais-type", "client": "Type Faux", "quantite": "trois",
     "prix_unitaire": 10000, "date_evenement": "2027-01-10"},
    {"id": "hors-choix", "client": "Hors Choix", "formule": "Gold",
     "quantite": 1, "prix_unitaire": 10000, "date_evenement": "2027-01-10"},
]
json.dump(defective, open("dist/m48/enregistrements-defectueux.json", "w"))
code, merge = cli("merge", "examples/publipostage.json",
                  "dist/m48/enregistrements-defectueux.json",
                  "--to", "pdf", "--out", "dist/m48-defectueux")
print(f"  merge exit={code} ok={merge['records_ok']}/{merge['records_total']} "
      f"exportés={merge['records_exported']}")
check("separate défectueux : exit 2, 1 exporté, 3 bloqués rapportés",
      code == 2 and merge["records_ok"] == 1 and merge["records_exported"] == 1
      and [r["exported"] for r in merge["records"]] == [True, False, False, False])
missing = merge["records"][1]
check("manquante localisée (client, VARIABLE_UNRESOLVED)",
      any(d["code"] == "VARIABLE_UNRESOLVED"
          and d["measure"]["variable"] == "client"
          for d in missing["diagnostics"]))
check("type incorrect localisé ($.values.quantite)",
      any(e["path"] == "$.values.quantite"
          for e in merge["records"][2]["validation_errors"]))
check("choix hors liste localisé ($.values.formule)",
      any(e["path"] == "$.values.formule"
          for e in merge["records"][3]["validation_errors"]))
code, merge = cli("merge", "examples/publipostage.json",
                  "dist/m48/enregistrements-defectueux.json",
                  "--mode", "combined", "--to", "pdf",
                  "--out", "dist/m48-defectueux")
check("combined défectueux : défectueux exclus, combiné exporté",
      code == 2 and merge["records_included"] == 1
      and merge["combined"]["exported"])

print("=== 5. Limites anti-abus ===")
json.dump([{"client": f"C{i}", "quantite": 1, "prix_unitaire": 1,
             "date_evenement": "2027-01-01"} for i in range(201)],
          open("dist/m48/trop.json", "w"))
code, payload = cli("merge", "examples/publipostage.json", "dist/m48/trop.json",
                    "--out", "dist/m48-defectueux")
check("201 enregistrements refusés (maximum 200)",
      code == 3 and "200" in payload["error"])
with open("dist/m48/gros.csv", "w") as f:
    f.write("client;quantite;prix_unitaire;date_evenement\n")
    f.write("X" * (2 * 1024 * 1024) + ";1;1;2027-01-01\n")
code, payload = cli("merge", "examples/publipostage.json", "dist/m48/gros.csv",
                    "--out", "dist/m48-defectueux")
check("CSV de plus de 2 Mio refusé", code == 3 and "CSV" in payload["error"])

print("=== 6. Patches variables/valeurs/champ ===")
patch = {"operations": [
    {"op": "set_values", "values": {"ville": "Parakou"}},
    {"op": "set_field", "block": "intro", "run": 0,
     "field": {"kind": "variable", "name": "client"}},
]}
json.dump(patch, open("dist/m48/patch.json", "w"))
code, payload = cli("apply", "examples/publipostage.json", "dist/m48/patch.json",
                    "--out", "dist/m48/publipostage-patche.json")
check("apply patches M4.8", code == 0)
code, audit = cli("audit", "dist/m48/publipostage-patche.json")
check("document patché toujours score 100", code == 0 and audit["score"] == 100)

print("=== 7. Égalité CLI / MCP / API (fusion) ===")
def core_records(payload):
    return [{k: r[k] for k in ("index", "name", "ok", "score", "pages",
                                "diagnostics", "field_issues")}
            for r in payload["records"]]
code, cli_merge = cli("merge", "examples/publipostage.json",
                      "examples/publipostage-enregistrements.json",
                      "--to", "json", "--out", "dist/m48-fusion",
                      "--now", "2026-12-20T14:30:00")
mcp = subprocess.Popen([BIN, "mcp", "--root", "dist/m48"],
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
                           "clientInfo": {"name": "demo-m48", "version": "0"}})
mcp.stdin.write(json.dumps({"jsonrpc": "2.0",
                            "method": "notifications/initialized"}) + "\n")
mcp.stdin.flush()
tools = [t["name"] for t in mcp_request("tools/list", {})["tools"]]
check("outil MCP document_merge listé", "document_merge" in tools)
result = mcp_request("tools/call", {"name": "document_merge", "arguments": {
    "document": example, "records": records, "to": ["json"],
    "out": "fusion-mcp", "now": "2026-12-20T14:30:00"}})
check("MCP fusion == CLI (rapports par enregistrement)",
      core_records(result["structuredContent"]) == core_records(cli_merge))
resources = mcp_request("resources/list", {})
uris = [r["uri"] for r in resources["resources"]]
check("ressource MCP publipostage listée",
      "pagette://examples/publipostage" in uris)
mcp.stdin.close()
mcp.wait(timeout=10)

env = dict(os.environ, PAGETTE_API_TOKEN="demo-m48")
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
    f"http://{addr}/v1/merge",
    data=json.dumps({"document": example, "records": records,
                     "to": ["json"], "now": "2026-12-20T14:30:00"}).encode(),
    method="POST")
request.add_header("Authorization", "Bearer demo-m48")
request.add_header("Content-Type", "application/json")
with urllib.request.urlopen(request, timeout=30) as response:
    status, payload = response.status, json.loads(response.read())
check("API fusion 200 == CLI (rapports par enregistrement)",
      status == 200 and core_records(payload) == core_records(cli_merge))
check("API fusion : documents inline, aucun écrit serveur",
      payload["records"][0]["files"][0]["document"]["id"]
      == "publipostage-aicha-bello")
api.terminate()
api.wait(timeout=10)

sys.exit(FAIL)
PY
CODE=${PIPESTATUS[0]}
FAIL=$CODE

echo "=== 8. Ouverture réelle LibreOffice ==="
if command -v soffice >/dev/null 2>&1; then
  rm -f dist/m48-lo/publipostage.pdf dist/m48-lo/publipostage-aicha-bello.pdf
  soffice --headless --norestore --convert-to pdf --outdir dist/m48-lo \
    dist/m48/publipostage.docx dist/m48-fusion/publipostage-aicha-bello.docx \
    > dist/demo-m48-soffice.log 2>&1
  CODE=$?
  cat dist/demo-m48-soffice.log
  if [ "$CODE" -eq 0 ] && [ -f dist/m48-lo/publipostage.pdf ] \
     && [ -f dist/m48-lo/publipostage-aicha-bello.pdf ]; then
    TEXT=$(pdftotext -layout dist/m48-lo/publipostage.pdf -)
    MERGED=$(pdftotext -layout dist/m48-lo/publipostage-aicha-bello.pdf -)
    echo "  LibreOffice modèle : $(pdfinfo dist/m48-lo/publipostage.pdf | awk '/^Pages:/ {print $2}') page(s)"
    if echo "$TEXT" | grep -q "Aïcha Bello" \
       && echo "$TEXT" | grep -q "40 500 FCFA" \
       && echo "$MERGED" | grep -q "Aïcha Bello" \
       && echo "$MERGED" | grep -q "Cotonou" \
       && ! echo "$TEXT" | grep -q "{{"; then
      echo "  OK   conversion LibreOffice, champs et valeurs résolus"
    else
      echo "  ÉCHEC texte LibreOffice"
      echo "$TEXT" | head -n 30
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
  echo "DÉMO M4.8 : TOUT PASSE"
else
  echo "DÉMO M4.8 : ÉCHECS (voir ci-dessus)"
fi
exit "$FAIL"
