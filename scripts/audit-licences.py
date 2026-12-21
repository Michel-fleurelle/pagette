#!/usr/bin/env python3
"""Audit licences du lockfile + SBOM (M5).

cargo-deny / cargo-audit ne sont pas installés sur la machine de
préparation (vérifié le 2026-12-20, aucune installation système) :
ce script est l'équivalent documenté et reproductible. Il lit
`cargo metadata --offline --locked` (367 paquets), évalue chaque
expression de licence SPDX (OR = une alternative permise suffit,
AND = toutes doivent l'être), refuse toute licence copyleft retenue,
et émet un SBOM CycloneDX 1.5 JSON. `deny.toml` à la racine prépare
le même contrôle pour cargo-deny quand il sera disponible en CI ;
cargo-audit (base d'avis RustSec, réseau) reste une étape CI/release,
pas un contrôle local hors ligne.

Usage : python3 scripts/audit-licences.py [--sbom dist/sbom.cdx.json]
        [--rapport dist/audit-licences.json]
"""
import argparse
import collections
import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ALLOWED = {
    "MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "Zlib",
    "Unicode-3.0", "Unlicense", "0BSD", "CC0-1.0", "BSL-1.0",
    "Apache-2.0 WITH LLVM-exception",
}


def evaluate(expr):
    """True si l'expression SPDX peut être satisfaite par des licences permises."""
    expr = expr.replace("/", " OR ")  # anciennes notations MIT/Apache-2.0
    tokens = re.findall(r"\(|\)|AND|OR|[A-Za-z0-9.+-]+(?: WITH [A-Za-z0-9.+-]+)?", expr)
    pos = 0

    def parse_or():
        nonlocal pos
        value = parse_and()
        while pos < len(tokens) and tokens[pos] == "OR":
            pos += 1
            value = parse_and() or value
        return value

    def parse_and():
        nonlocal pos
        value = parse_atom()
        while pos < len(tokens) and tokens[pos] == "AND":
            pos += 1
            value = parse_atom() and value
        return value

    def parse_atom():
        nonlocal pos
        if pos >= len(tokens):
            return False
        tok = tokens[pos]
        pos += 1
        if tok == "(":
            value = parse_or()
            if pos < len(tokens) and tokens[pos] == ")":
                pos += 1
            return value
        return tok in ALLOWED

    return parse_or() and pos == len(tokens)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--sbom", default=str(ROOT / "dist/sbom.cdx.json"))
    ap.add_argument("--rapport", default=str(ROOT / "dist/audit-licences.json"))
    args = ap.parse_args()

    meta = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--offline", "--locked"],
        cwd=ROOT, text=True))
    workspace = set(meta["workspace_members"])
    packages = sorted(meta["packages"], key=lambda p: (p["name"], p["version"]))
    expressions = collections.Counter()
    refused, alternatives_not_taken = [], []
    components = []
    for p in packages:
        expr = p.get("license") or ""
        expressions[expr or "(aucune)"] += 1
        if not expr or not evaluate(expr):
            refused.append({"name": p["name"], "version": p["version"], "license": expr})
        if "LGPL" in expr:
            alternatives_not_taken.append(
                {"name": p["name"], "version": p["version"], "license": expr,
                 "note": "alternative copyleft non retenue, OR satisfait par une licence permise"})
        comp = {
            "type": "library",
            "name": p["name"],
            "version": p["version"],
            "purl": f"pkg:cargo/{p['name']}@{p['version']}",
            "licenses": [{"expression": expr}] if expr else [],
            "properties": [{"name": "pagette:workspace",
                            "value": str(p["id"] in workspace).lower()}],
        }
        if p.get("checksum"):
            comp["hashes"] = [{"alg": "SHA-256", "content": p["checksum"]}]
        if p.get("repository"):
            comp["externalReferences"] = [{"type": "vcs", "url": p["repository"]}]
        components.append(comp)

    sbom = {
        "bomFormat": "CycloneDX", "specVersion": "1.5", "version": 1,
        "metadata": {
            "component": {"type": "application", "name": "pagette", "version": "0.1.0",
                          "licenses": [{"expression": "Apache-2.0"}]},
            "tools": [{"vendor": "pagette", "name": "scripts/audit-licences.py"}],
        },
        "components": components,
    }
    Path(args.sbom).parent.mkdir(parents=True, exist_ok=True)
    Path(args.sbom).write_text(json.dumps(sbom, indent=2, ensure_ascii=False) + "\n")

    report = {
        "packages": len(packages),
        "workspace_crates": len(workspace),
        "expressions": dict(expressions.most_common()),
        "allowed": sorted(ALLOWED),
        "refused": refused,
        "copyleft_alternatives_not_taken": alternatives_not_taken,
        "cargo_deny_available": shutil.which("cargo-deny") is not None,
        "cargo_audit_available": shutil.which("cargo-audit") is not None,
        "sbom": args.sbom,
        "ok": not refused,
    }
    Path(args.rapport).write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    print(json.dumps(report, indent=2, ensure_ascii=False))
    if refused:
        print(f"ÉCHEC licences : {refused}", file=sys.stderr)
        return 1
    print(f"licences OK : {len(packages)} paquets, aucune licence copyleft retenue, "
          f"SBOM {args.sbom}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
