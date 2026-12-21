#!/usr/bin/env python3
"""Génère docs/DIAGNOSTICS.md depuis `pagette diagnostics` et les mesures
réelles des fixtures tests/fixtures/diagnostics/ (exemples mesurés)."""
import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = os.environ.get("PAGETTE_BIN")
if not BIN:
    candidates = [
        ROOT.parent / "pagette-spike/target/release/pagette",
        ROOT.parent / "pagette-spike/target/debug/pagette",
    ]
    existing = [c for c in candidates if c.exists()]
    BIN = str(max(existing, key=lambda c: c.stat().st_mtime))


def run(*args):
    out = subprocess.run([BIN, *args], capture_output=True, text=True, cwd=ROOT)
    return json.loads(out.stdout)


catalogue = run("diagnostics")["diagnostics"]
manifest = json.loads((ROOT / "tests/fixtures/diagnostics/manifest.json").read_text())
examples = {}
for fixture in manifest["fixtures"]:
    payload = run("audit", f"tests/fixtures/diagnostics/{fixture['defective']}")
    diag = next(d for d in payload["diagnostics"] if d["code"] == fixture["code"])
    examples[fixture["code"]] = (fixture, diag)

lines = [
    "# Catalogue de diagnostics pagette",
    "",
    "Généré par `scripts/gen-diagnostics-doc.py` depuis `pagette diagnostics`",
    "et les fixtures `tests/fixtures/diagnostics/` (exemples mesurés, pas simulés).",
    "Un agent peut lister le même catalogue en JSON : `pagette diagnostics`.",
    "",
    "Score qualité : 100 − 25 par erreur − 5 par avertissement, plancher 0.",
    "L'export est bloqué tant qu'une erreur subsiste (`--force` pour passer outre).",
    "★ = correction automatique sûre appliquée par `pagette fix --safe`",
    "(boucle fix → ré-audit, sans régression).",
    "",
    "| Code | Sévérité | Famille | ★ | Source de la mesure |",
    "|---|---|---|---|---|",
]
for entry in catalogue:
    star = "★" if entry["safe_fix"] else "—"
    lines.append(
        f"| `{entry['code']}` | {entry['severity']} | {entry['family']} | {star} | {entry['source']} |"
    )
lines.append("")

for entry in catalogue:
    code = entry["code"]
    star = " ★" if entry["safe_fix"] else ""
    lines += [
        f"## {code}{star}",
        "",
        f"- **Sévérité** : {entry['severity']} · **Famille** : {entry['family']} · "
        f"**Mesure** : {entry['source']}",
        f"- **Résumé** : {entry['summary']}",
        f"- **Champs `measure`** : `{entry['measure']}`",
        f"- **Correction** : {entry['correction']}",
    ]
    if code in examples:
        fixture, diag = examples[code]
        lines += [
            f"- **Exemple mesuré** (`tests/fixtures/diagnostics/{fixture['defective']}`) : "
            f"« {diag['message']} »",
            f"  `measure` = `{json.dumps(diag['measure'], ensure_ascii=False)}`",
        ]
    else:
        lines.append(
            "- **Exemple** : aucun document de test dédié (garde moteur)."
        )
    lines.append("")

lines += [
    "## Limites de mesure connues",
    "",
    "- Bbox texte : y approximatif (ligne de base − 0,8 × corps, hauteur = corps,",
    "  spike S0) ; x et largeur sont mesurés. Tolérance TEXT_OVERFLOW de 1,2 mm",
    "  car le texte justifié déborde mesuré jusqu'à ~0,7 mm (espace finale).",
    "- Marqueurs de liste à Span détaché : hors bbox du bloc liste.",
    "- `COLUMN_IMBALANCE` ne juge que la dernière page du bloc/section et exige",
    "  un écart > 15 mm et > 35 % : les fins de texte courtes ne sont pas punies.",
    "- `IMAGE_LOW_RESOLUTION` : seuil 150 dpi (impression) ; SVG ignoré",
    "  (vectoriel) ; formats raster lus sans dépendance : PNG, JPEG, GIF, WebP VP8X.",
    "- `CONTRAST_TOO_LOW` : paires de jetons du thème et couleurs de run",
    "  (M4.5, fond effectif : surlignage, en-tête de tableau, encadré, blanc),",
    "  seuil WCAG AA 4,5:1 (3:1 en grand texte), calculé sur le modèle",
    "  (pas sur les pixels du rendu).",
    "- `FONT_MISSING` : police du thème (`scope: theme`) ou d'un run",
    "  (`scope: run`, localisée au bloc, M4.5).",
    "- `TOC_STALE` : ne concerne que les sommaires avec instantané `entries` ;",
    "  un sommaire automatique sans `entries` est toujours frais par construction.",
    "- `GLYPH_MISSING` : couverture des polices embarquées uniquement ; une",
    "  police système non embarquée n'est jamais consultée (rendu déterministe).",
    "- `VARIABLE_UNRESOLVED` (M4.8) : mesuré sur le modèle résolu (variables,",
    "  valeurs, défauts, expressions, conditions), localisé au bloc ou au",
    "  chemin JSON ; bloque l'export comme toute erreur.",
    "",
]

out = ROOT / "docs/DIAGNOSTICS.md"
out.write_text("\n".join(lines))
print(f"{out} : {len(catalogue)} codes")
