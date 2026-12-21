#!/usr/bin/env python3
"""Corpus doré pagette (M5) : régénération assertée.

Chaque document de corpus/ doit auditer à score 100, zéro diagnostic,
exporter en PDF + DOCX vérifiés (en-tête PDF, pages, intégrité ZIP/OOXML),
et son DOCX doit s'ouvrir sous LibreOffice quand il est disponible
(conversion DOCX -> PDF). Le devis/facture est en plus fusionné en
publipostage JSON et CSV (3 enregistrements, tous score 100).

Usage : python3 scripts/corpus.py [--bin CHEMIN] [--out DOSSIER]
        [--no-libreoffice]
Code de sortie 0 si tout passe, 1 sinon. Rapport JSON sur stdout,
résumé humain sur stderr.
"""
import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import time
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DOCS = [
    ("rapport", 5, 5),
    ("lettre", 1, 3),
    ("cours", 2, 4),
    ("devis-facture", 1, 1),
    ("memoire", 3, 6),
    ("cv", 1, 2),
    ("affiche", 1, 1),
]


def find_bin(explicit):
    if explicit:
        return Path(explicit)
    if os.environ.get("PAGETTE_BIN"):
        return Path(os.environ["PAGETTE_BIN"])
    candidates = []
    if os.environ.get("CARGO_TARGET_DIR"):
        candidates.append(Path(os.environ["CARGO_TARGET_DIR"]) / "release/pagette")
    candidates += [
        ROOT / "target/release/pagette",
        ROOT.parent / "pagette-spike/target/release/pagette",
    ]
    for c in candidates:
        if c.exists():
            return c
    raise SystemExit("binaire pagette introuvable : cargo build --release d'abord")


def run(cmd, timeout=120):
    t0 = time.time()
    p = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
    return p.returncode, p.stdout, p.stderr, round((time.time() - t0) * 1000)


def pdf_pages(path):
    if shutil.which("pdfinfo"):
        out = subprocess.run(["pdfinfo", str(path)], capture_output=True, text=True)
        m = re.search(r"^Pages:\s+(\d+)", out.stdout, re.M)
        if m:
            return int(m.group(1))
    data = path.read_bytes()
    return len(re.findall(rb"/Type\s*/Page[^s]", data)) or None


def check_docx(path):
    assert path.read_bytes()[:2] == b"PK", f"{path} : pas un ZIP/DOCX"
    with zipfile.ZipFile(path) as z:
        bad = z.testzip()
        assert bad is None, f"{path} : membre corrompu {bad}"
        names = z.namelist()
        assert "word/document.xml" in names, f"{path} : word/document.xml absent"
        xml = z.read("word/document.xml").decode("utf-8", "replace")
        assert len(xml) > 500, f"{path} : document.xml suspect ({len(xml)} octets)"
    return {"bytes": path.stat().st_size, "members": len(names)}


def check_pdf(path, expected_pages):
    data = path.read_bytes()
    assert data[:5] == b"%PDF-", f"{path} : en-tête PDF absent"
    pages = pdf_pages(path)
    if pages is not None:
        assert pages == expected_pages, f"{path} : {pages} pages PDF, {expected_pages} attendues"
    return {"bytes": len(data), "pages": pages}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin")
    ap.add_argument("--out", default=str(ROOT / "dist/corpus"))
    ap.add_argument("--no-libreoffice", action="store_true")
    args = ap.parse_args()
    binary = find_bin(args.bin)
    out = Path(args.out)
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    soffice = None if args.no_libreoffice else shutil.which("soffice")
    report = {"binary": str(binary), "libreoffice": soffice, "documents": [], "ok": True}

    for name, min_pages, max_pages in DOCS:
        doc = ROOT / "corpus" / f"{name}.json"
        entry = {"name": name}
        code, stdout, stderr, ms = run([str(binary), "audit", str(doc)])
        audit = json.loads(stdout)
        assert code == 0, f"{name} : audit exit {code} {stderr}"
        assert audit["score"] == 100, f"{name} : score {audit['score']} != 100"
        assert audit["diagnostics"] == [], f"{name} : diagnostics {audit['diagnostics']}"
        assert min_pages <= audit["pages"] <= max_pages, (
            f"{name} : {audit['pages']} pages hors [{min_pages},{max_pages}]"
        )
        entry.update(score=100, pages=audit["pages"], audit_ms=ms)
        dest = out / name
        code, stdout, stderr, ms = run(
            [str(binary), "export", str(doc), "--to", "pdf,docx", "--out", str(dest)]
        )
        exp = json.loads(stdout)
        assert code == 0 and exp["ok"] and exp["score"] == 100, f"{name} : export {stdout} {stderr}"
        pdf = next(Path(f) for f in exp["files"] if f.endswith(".pdf"))
        docx = next(Path(f) for f in exp["files"] if f.endswith(".docx"))
        entry["pdf"] = check_pdf(pdf, audit["pages"])
        entry["docx"] = check_docx(docx)
        entry["export_ms"] = ms
        if soffice:
            lo = dest / "libreoffice"
            lo.mkdir()
            code, stdout, stderr, ms = run(
                [soffice, "--headless", "--norestore", "--convert-to", "pdf",
                 "--outdir", str(lo), str(docx)], timeout=180)
            converted = list(lo.glob("*.pdf"))
            assert code == 0 and converted, f"{name} : LibreOffice a échoué {stdout} {stderr}"
            entry["libreoffice_pdf"] = {
                "bytes": converted[0].stat().st_size,
                "pages": pdf_pages(converted[0]),
                "ms": ms,
            }
            assert converted[0].read_bytes()[:5] == b"%PDF-"
        report["documents"].append(entry)
        print(f"corpus {name} : score 100, {audit['pages']} page(s), PDF+DOCX OK"
              + (", LibreOffice OK" if soffice else ""), file=sys.stderr)

    # Publipostage du devis/facture : JSON separate + CSV combined.
    for label, records, mode in [
        ("json-separate", "devis-facture-enregistrements.json", "separate"),
        ("csv-combined", "devis-facture-enregistrements.csv", "combined"),
    ]:
        dest = out / f"fusion-{label}"
        code, stdout, stderr, ms = run(
            [str(binary), "merge", str(ROOT / "corpus/devis-facture.json"),
             str(ROOT / "corpus" / records), "--mode", mode,
             "--to", "pdf,docx,json", "--out", str(dest)])
        merge = json.loads(stdout)
        assert code == 0 and merge["ok"], f"fusion {label} : {stdout} {stderr}"
        assert merge["records_total"] == 3 and merge["records_ok"] == 3, merge
        for rec in merge["records"]:
            assert rec["score"] == 100 and rec["diagnostics"] == [], rec
            assert rec["values"]["total_net"] == round(
                rec["values"]["total"] * (1 - rec["values"]["remise"])), rec["values"]
        files = sorted(p.name for p in dest.iterdir())
        assert any(f.endswith(".pdf") for f in files) and any(f.endswith(".docx") for f in files)
        report.setdefault("merges", []).append(
            {"label": label, "records_ok": 3, "files": files, "ms": ms})
        print(f"corpus fusion {label} : 3/3 enregistrements score 100", file=sys.stderr)

    report["total_documents"] = len(report["documents"])
    (out / "rapport-corpus.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    print(json.dumps(report, indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except AssertionError as e:
        print(f"ÉCHEC corpus : {e}", file=sys.stderr)
        sys.exit(1)
