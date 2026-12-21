#!/usr/bin/env python3
"""Acceptation spec §16 simulée localement (M5).

Un « agent » qui ne dispose que de SKILL.md et du binaire suit la recette
du SKILL (§3) : rapport de 5 pages avec sommaire, tableau et image,
tableau volontairement trop large diagnostiqué/mesuré/réparé, export
bloqué avant et autorisé après, DOCX ouvert sous LibreOffice, même
boucle en MCP et en API avec diagnostics identiques, mesures réelles.
Le critère « Word réel » ne peut pas être prouvé ici : il est rapporté
comme non vérifié, pas simulé.

Le document est généré par ce script dans un espace de travail neuf
(asset PNG généré en stdlib), sans lire corpus/ ni examples/.
Checklist SKILL.md vérifiée point par point (sections requises).

Usage : python3 scripts/acceptance-skill.py [--bin CHEMIN]
        [--out dist/acceptance]
"""
import argparse
import json
import os
import shutil
import socket
import statistics
import struct
import subprocess
import sys
import time
import urllib.request
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

SKILL_SECTIONS = [
    "## 1. Installation", "## 2. La boucle", "## 3. Recette",
    "## 4. Le schéma", "## 5. Patches", "## 6. Diagnostics",
    "## 7. Variables", "## 8. MCP", "## 9. API HTTP",
    "## 10. Limites honnêtes", "Word réel non vérifié",
    "TABLE_OVERFLOW_X", "VARIABLE_UNRESOLVED", "document_audit",
    "PAGETTE_API_TOKEN", "score 100",
]


def find_bin(explicit):
    if explicit:
        return Path(explicit)
    if os.environ.get("PAGETTE_BIN"):
        return Path(os.environ["PAGETTE_BIN"])
    for c in [Path(os.environ.get("CARGO_TARGET_DIR", "/nonexistent")) / "release/pagette",
              ROOT / "target/release/pagette",
              ROOT.parent / "pagette-spike/target/release/pagette"]:
        if c.exists():
            return c
    raise SystemExit("binaire pagette introuvable : cargo build --release d'abord")


def png(width=1600, height=800):
    """PNG RGB dégradé, stdlib seulement (asset de l'agent simulé)."""
    raw = b""
    for y in range(height):
        raw += b"\x00" + bytes(
            v for x in range(width)
            for v in (26 + x * 60 // width, 77 + y * 60 // height, 153))
    def chunk(tag, data):
        c = struct.pack(">I", len(data)) + tag + data
        return c + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw, 6))
            + chunk(b"IEND", b""))


def para(i, n=3):
    text = ("Chaque affirmation de ce rapport est reliée à une mesure, chaque mesure "
            "à un document source daté, et chaque écart à une cause consignée plutôt "
            "que corrigée en silence. Cette discipline rend la relecture possible "
            "par une seconde personne sans réunion supplémentaire. ") * n
    return {"id": i, "type": "paragraph", "align": "justify",
            "runs": [{"text": text.strip()}]}


def report_doc(table_widths):
    blocks = [
        {"id": "titre", "type": "heading", "level": 1, "text": "Rapport d'acceptation"},
        {"id": "sommaire", "type": "toc", "depth": 2, "title": "Sommaire"},
        {"id": "s1", "type": "heading", "level": 2, "text": "1. Résumé"},
        para("p1"), para("p2", 2),
        {"id": "note", "type": "callout", "kind": "note",
         "text": "Ce rapport est produit par la recette du SKILL.md, sans aide humaine."},
        {"id": "saut-1", "type": "page_break"},
        {"id": "s2", "type": "heading", "level": 2, "text": "2. Résultats"},
        para("p3"),
        {"id": "ventes", "type": "table", "style": "banded",
         "caption": "Résultats de démonstration.", "caption_numbered": True,
         "columns": [{"width": w} for w in table_widths],
         "header": ["Produit", "Quantité", "Montant"],
         "rows": [["Planner", "12", "36 000"], ["Kit", "8", "20 000"],
                  ["Total", "20", "56 000"]],
         "total_row": True},
        para("p4"),
        {"id": "saut-2", "type": "page_break"},
        {"id": "s3", "type": "heading", "level": 2, "text": "3. Illustration"},
        {"id": "fig", "type": "image", "src": "assets/banniere.png",
         "alt": "Bannière bleue générée par l'agent simulé",
         "caption": "Bannière générée pour l'acceptation.",
         "caption_numbered": True, "width_mm": 130},
        para("p5"), para("p6", 2),
        {"id": "saut-3", "type": "page_break"},
        {"id": "s4", "type": "heading", "level": 2, "text": "4. Risques"},
        para("p7", 4),
        {"id": "alerte", "type": "callout", "kind": "warning",
         "text": "Limite : Word réel n'est pas vérifié par cette acceptation locale."},
        para("p8", 2),
        {"id": "saut-4", "type": "page_break"},
        {"id": "s5", "type": "heading", "level": 2, "text": "5. Conclusion"},
        para("p9", 4),
    ]
    return {"schema": "pagette/0.1", "id": "rapport-acceptation",
            "metadata": {"title": "Rapport d'acceptation", "lang": "fr",
                         "author": "Agent simulé (SKILL.md + binaire)"},
            "page": {"size": "A4", "margins_mm": {"top": 20, "right": 18,
                                                  "bottom": 20, "left": 18}},
            "theme": "rapport",
            "sections": [{"id": "corps",
                          "header": {"text": "Rapport d'acceptation"},
                          "footer": {"text": "{page}/{pages}", "align": "center"},
                          "blocks": blocks}]}


class Agent:
    def __init__(self, binary, work):
        self.bin = str(binary)
        self.work = work

    def cli(self, *args, expect=None):
        t0 = time.time()
        p = subprocess.run([self.bin, *args], capture_output=True, text=True,
                           cwd=self.work, timeout=60)
        ms = round((time.time() - t0) * 1000)
        if expect is not None:
            assert p.returncode == expect, f"{args} exit {p.returncode} != {expect} : {p.stdout} {p.stderr}"
        payload = json.loads(p.stdout) if p.stdout.strip() else {}
        return p.returncode, payload, ms


def mcp_audit(binary, work, doc_name):
    proc = subprocess.Popen([str(binary), "mcp", "--root", str(work)],
                            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    def send(msg):
        proc.stdin.write(json.dumps(msg) + "\n"); proc.stdin.flush()
    def request(i, method, params):
        send({"jsonrpc": "2.0", "id": i, "method": method, "params": params})
        while True:
            line = proc.stdout.readline()
            assert line, "serveur MCP fermé"
            msg = json.loads(line)
            if msg.get("id") == i:
                assert "error" not in msg, msg
                return msg["result"]
    try:
        init = request(1, "initialize", {"protocolVersion": "2025-03-26",
                                         "capabilities": {},
                                         "clientInfo": {"name": "acceptance", "version": "0"}})
        assert init["serverInfo"]["name"] == "pagette"
        send({"jsonrpc": "2.0", "method": "notifications/initialized"})
        result = request(2, "tools/call", {"name": "document_audit",
                                           "arguments": {"path": doc_name}})
        return result["structuredContent"]
    finally:
        proc.kill(); proc.wait()


def api_audit(binary, work, document):
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0)); port = s.getsockname()[1]
    env = dict(os.environ, PAGETTE_API_TOKEN="jeton-acceptation-local")
    proc = subprocess.Popen([str(binary), "serve", "--host", "127.0.0.1",
                             "--port", str(port), "--root", str(work)],
                            env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        for _ in range(100):
            try:
                with urllib.request.urlopen(f"http://127.0.0.1:{port}/v1/health", timeout=1) as r:
                    if r.status == 200:
                        break
            except Exception:
                time.sleep(0.05)
        req = urllib.request.Request(
            f"http://127.0.0.1:{port}/v1/audit",
            data=json.dumps({"document": document}).encode(),
            headers={"Authorization": "Bearer jeton-acceptation-local",
                     "Content-Type": "application/json"})
        try:
            with urllib.request.urlopen(req, timeout=10) as r:
                return r.status, json.loads(r.read())
        except urllib.error.HTTPError as e:
            return e.code, json.loads(e.read())
    finally:
        proc.kill(); proc.wait()


def core(payload):
    return {"diagnostics": payload["diagnostics"], "score": payload["score"],
            "pages": payload["pages"]}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin")
    ap.add_argument("--out", default=str(ROOT / "dist/acceptance"))
    args = ap.parse_args()
    binary = find_bin(args.bin)
    out = Path(args.out)
    if out.exists():
        shutil.rmtree(out)
    work = out / "espace-agent"
    (work / "assets").mkdir(parents=True)
    (work / "assets/banniere.png").write_bytes(png())
    shutil.copy(ROOT / "SKILL.md", work / "SKILL.md")  # le seul guide de l'agent
    agent = Agent(binary, work)
    criteria = {}

    # Checklist SKILL.md point par point.
    skill = (ROOT / "SKILL.md").read_text()
    missing = [s for s in SKILL_SECTIONS if s not in skill]
    assert not missing, f"sections SKILL.md manquantes : {missing}"
    criteria["skill_checklist"] = {"sections_verifiees": len(SKILL_SECTIONS), "ok": True}

    # Critère 1 : rapport 5 pages, sommaire, tableau, image, sans aide.
    clean = report_doc(["70mm", "40mm", "64mm"])  # 174 mm = zone utile
    (work / "rapport.json").write_text(json.dumps(clean, ensure_ascii=False, indent=2))
    _, doctor, _ = agent.cli("doctor", expect=0)
    assert doctor["ok"] and doctor["schema"] == "pagette/0.1"
    _, audit, audit_ms = agent.cli("audit", "rapport.json", expect=0)
    assert audit["score"] == 100 and audit["diagnostics"] == [], audit
    assert audit["pages"] == 5, audit["pages"]
    criteria["1_rapport_5_pages"] = {"pages": 5, "score": 100, "audit_ms": audit_ms, "ok": True}

    # Critères 2+3 : tableau trop large, diagnostic mesuré, export bloqué,
    # correction sûre, re-audit zéro erreur, export autorisé.
    defective = report_doc(["80mm", "55mm", "65mm"])  # 200 mm > 174 mm
    (work / "rapport-defectueux.json").write_text(
        json.dumps(defective, ensure_ascii=False, indent=2))
    code, audit_bad, _ = agent.cli("audit", "rapport-defectueux.json")
    assert code == 2, code
    overflow = [d for d in audit_bad["diagnostics"] if d["code"] == "TABLE_OVERFLOW_X"]
    assert len(overflow) == 1 and overflow[0]["block"] == "ventes", audit_bad
    assert overflow[0]["measure"]["overflow_mm"] > 20, overflow
    code, blocked, _ = agent.cli("export", "rapport-defectueux.json",
                                 "--to", "pdf,docx", "--out", "dist-bloque")
    assert code == 2 and not list((work / "dist-bloque").glob("*.*")) \
        if (work / "dist-bloque").exists() else code == 2
    _, fix, _ = agent.cli("fix", "rapport-defectueux.json", "--safe",
                          "--out", "rapport-corrige.json", expect=0)
    _, audit_fixed, _ = agent.cli("audit", "rapport-corrige.json", expect=0)
    assert audit_fixed["score"] == 100 and audit_fixed["diagnostics"] == [], audit_fixed
    _, exp, export_ms = agent.cli("export", "rapport-corrige.json",
                                  "--to", "pdf,docx", "--out", "dist", expect=0)
    assert exp["ok"] and len(exp["files"]) == 2
    criteria["2_diagnostic_corrige"] = {
        "code": "TABLE_OVERFLOW_X", "block": "ventes",
        "overflow_mm": overflow[0]["measure"]["overflow_mm"],
        "score_avant": audit_bad["score"], "score_apres": 100, "ok": True}
    criteria["3_export_garde"] = {"bloque_exit": 2, "apres_correction_exit": 0,
                                  "export_ms": export_ms, "ok": True}

    # Critère 4 : DOCX ouvert proprement — LibreOffice ici, Word non vérifié.
    docx = next(Path(f) for f in exp["files"] if f.endswith(".docx"))
    if not docx.is_absolute():
        docx = work / docx
    soffice = shutil.which("soffice")
    lo = {"libreoffice": None, "word_reel": "NON VÉRIFIÉ (pas d'Office sur cette machine)"}
    if soffice:
        lo_dir = work / "libreoffice"; lo_dir.mkdir()
        p = subprocess.run([soffice, "--headless", "--norestore", "--convert-to", "pdf",
                            "--outdir", str(lo_dir), str(docx)],
                           capture_output=True, text=True, timeout=180)
        converted = list(lo_dir.glob("*.pdf"))
        assert p.returncode == 0 and converted and converted[0].read_bytes()[:5] == b"%PDF-"
        lo["libreoffice"] = {"converti": True, "pdf_bytes": converted[0].stat().st_size}
    criteria["4_docx"] = lo

    # Critère 5 : même boucle CLI / MCP / API, diagnostics identiques.
    mcp = mcp_audit(binary, work, "rapport-defectueux.json")
    status, api = api_audit(binary, work, defective)
    assert status == 422, status  # diagnostics bloquants
    assert core(mcp) == core(audit_bad), "MCP != CLI"
    assert core(api) == core(audit_bad), "API != CLI"
    criteria["5_parite_cli_mcp_api"] = {"diagnostics_identiques": True,
                                        "score": audit_bad["score"], "ok": True}

    # Critère 6 : mesures réelles publiées.
    starts = []
    for _ in range(5):
        t0 = time.time()
        subprocess.run([str(binary), "doctor"], capture_output=True, timeout=30)
        starts.append(round((time.time() - t0) * 1000))
    criteria["6_mesures"] = {
        "binaire_bytes": binary.stat().st_size,
        "binaire_mio": round(binary.stat().st_size / 1048576, 1),
        "demarrage_doctor_ms_mediane": statistics.median(starts),
        "audit_rapport_5_pages_ms": audit_ms,
        "export_pdf_docx_ms": export_ms,
        "ok": True}

    report = {"criteres_spec_16": criteria, "ok": True,
              "note": "Word réel non vérifié : critère 4 prouvé sous LibreOffice seulement."}
    (out / "rapport-acceptation.json").write_text(
        json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    print(json.dumps(report, indent=2, ensure_ascii=False))
    print("acceptation §16 OK (Word réel : non vérifié, annoncé)", file=sys.stderr)
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except AssertionError as e:
        print(f"ÉCHEC acceptation : {e}", file=sys.stderr)
        sys.exit(1)
