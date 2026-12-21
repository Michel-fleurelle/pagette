#!/usr/bin/env bash
# M4 : MCP stdio (rmcp) + API HTTP (axum), égalité stricte des
# diagnostics CLI / MCP / API et sécurité (jeton, corps borné, export
# gardé 422, confinement des chemins). Client MCP JSON-RPC réel sur les
# pipes du binaire, requêtes HTTP réelles, serveur localhost éphémère.
set -uo pipefail
source "$(dirname "$0")/env.sh"

BIN="${PAGETTE_BIN:-$CARGO_TARGET_DIR/release/pagette}"
if [ ! -x "$BIN" ]; then
  echo "Build release…"
  cargo build --release --jobs 2 || exit 1
fi
mkdir -p dist
export PAGETTE_BIN="$BIN"
python3 - <<'PY' | tee dist/demo-m4.log
import json, os, statistics, subprocess, sys, time, urllib.request, urllib.error

BIN = os.environ["PAGETTE_BIN"]
FAIL = 0
def check(desc, cond):
    global FAIL
    print(("  OK   " if cond else "  ÉCHEC ") + desc)
    if not cond:
        FAIL = 1

def core(payload):
    return {k: payload[k] for k in ("diagnostics", "score", "pages")}

defective = json.load(open("examples/rapport-defectueux.json"))
complet = json.load(open("examples/exemple-complet.json"))

print("=== 1. Référence CLI ===")
cli = subprocess.run([BIN, "audit", "examples/rapport-defectueux.json"],
                     capture_output=True, text=True)
cli_audit = json.loads(cli.stdout)
print(f"  CLI audit exit={cli.returncode} score={cli_audit['score']} "
      f"overflow={cli_audit['diagnostics'][0]['measure']['overflow_mm']} mm")
check("CLI exit 2, score 75", cli.returncode == 2 and cli_audit["score"] == 75)

print("=== 2. Client MCP stdio réel ===")
started = time.perf_counter()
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
            assert "error" not in message, message
            return message["result"]

init = mcp_request("initialize", {"protocolVersion": "2025-03-26", "capabilities": {},
                                  "clientInfo": {"name": "demo-m4", "version": "0"}})
mcp_start_ms = (time.perf_counter() - started) * 1000
mcp.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n")
mcp.stdin.flush()
print(f"  initialize : {init['serverInfo']['name']} {init['serverInfo']['version']} "
      f"protocole {init['protocolVersion']} en {mcp_start_ms:.0f} ms (démarrage inclus)")
tools = [t["name"] for t in mcp_request("tools/list", {})["tools"]]
print(f"  outils ({len(tools)}) : {', '.join(tools)}")
check("12 outils document_*/pagette_*", len(tools) == 12)
resources = [r["uri"] for r in mcp_request("resources/list", {})["resources"]]
print(f"  ressources : {', '.join(resources)}")
check("ressources schéma + diagnostics",
      "pagette://schema" in resources and "pagette://diagnostics" in resources)

def mcp_call(name, arguments):
    return mcp_request("tools/call", {"name": name, "arguments": arguments})

result = mcp_call("document_audit", {"document": defective})
check("MCP audit == CLI (diagnostics, score, pages)",
      core(result["structuredContent"]) == core(cli_audit))
check("MCP audit isError (bloquant)", result["isError"] is True)
result = mcp_call("document_audit", {"document": complet})
check("MCP exemple complet score 100", result["structuredContent"]["score"] == 100)
result = mcp_call("document_audit", {"path": "../SPEC-MVP.md"})
check("MCP chemin hors espace refusé",
      result["isError"] is True and "hors espace" in result["structuredContent"]["error"])
result = mcp_call("document_fix", {"document": defective, "dry_run": True})
check("MCP fix 75 -> 100", result["structuredContent"]["after"]["score"] == 100)
mcp.stdin.close()
mcp.wait(timeout=10)
check("MCP arrêt propre sur EOF", mcp.returncode == 0)

print("=== 3. API HTTP réelle (jeton, limites, export gardé) ===")
env = dict(os.environ, PAGETTE_API_TOKEN="jeton-demo")
api = subprocess.Popen([BIN, "serve", "--host", "127.0.0.1", "--port", "0",
                        "--root", "examples", "--max-body-bytes", "262144"],
                       env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
addr = None
while True:
    line = api.stderr.readline()
    assert line, "serveur API fermé au démarrage"
    if "http://" in line:
        addr = line.split("http://")[1].split()[0]
        break
print(f"  écoute http://{addr}")
import threading
threading.Thread(target=lambda: [None for _ in api.stderr], daemon=True).start()

def http(method, path, body=None, token="jeton-demo"):
    data = json.dumps(body).encode() if body is not None else None
    request = urllib.request.Request(f"http://{addr}{path}", data=data, method=method)
    if token:
        request.add_header("Authorization", f"Bearer {token}")
    if data:
        request.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(request, timeout=10) as response:
            return response.status, json.loads(response.read())
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read())

status, payload = http("GET", "/v1/health", token=None)
check("health sans jeton 200", status == 200 and payload["engine"] == "pagette")
status, _ = http("POST", "/v1/audit", {"document": defective}, token=None)
check("audit sans jeton 401", status == 401)
status, _ = http("POST", "/v1/audit", {"document": defective}, token="mauvais")
check("audit mauvais jeton 401", status == 401)

latencies = []
for _ in range(5):
    t0 = time.perf_counter()
    status, payload = http("POST", "/v1/audit", {"document": defective})
    latencies.append((time.perf_counter() - t0) * 1000)
print(f"  API audit défectueux : statut {status}, latence médiane {statistics.median(latencies):.0f} ms (n=5)")
check("API audit 422 == CLI", status == 422 and core(payload) == core(cli_audit))
status, payload = http("POST", "/v1/audit", {"document": complet})
check("API exemple complet 200 score 100", status == 200 and payload["score"] == 100)
status, payload = http("POST", "/v1/export", {"document": defective})
check("API export bloqué 422", status == 422 and payload["blocked"] is True)
status, payload = http("POST", "/v1/fix", {"document": defective})
check("API fix 75 -> 100 + document", status == 200
      and payload["after"]["score"] == 100 and "document" in payload)
corrected = payload["document"]
status, payload = http("POST", "/v1/export", {"document": corrected, "to": ["pdf", "docx"]})
check("API export base64 PDF+DOCX", status == 200 and len(payload["files"]) == 2
      and payload["files"][0]["content_base64"].startswith("JVBER"))
status, _ = http("POST", "/v1/audit", {"document": defective, "bourrage": "x" * 300000})
check("API corps trop gros 413", status == 413)
status, payload = http("GET", "/v1/diagnostics")
check("API catalogue 18 codes", status == 200 and len(payload["diagnostics"]) == 18)
api.terminate()
api.wait(timeout=10)

print("DÉMO M4 : TOUT PASSE" if FAIL == 0 else "DÉMO M4 : ÉCHEC")
sys.exit(FAIL)
PY
CODE=${PIPESTATUS[0]}
exit "$CODE"
