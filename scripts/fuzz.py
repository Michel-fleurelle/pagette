#!/usr/bin/env python3
"""Fuzzing borné des entrées pagette (M5), graine fixe, reproductible.

Catégories : JSON malformé (mutations d'octets), documents structurellement
hostiles (types faux, budgets dépassés, imbrications profondes, unicode,
assets sortants), patches invalides, publipostage hostile (enregistrements
et CSV), documents extrêmes dans les budgets (5 000 blocs, grand tableau,
mot immense), lignes MCP malformées.

Invariant asserté pour chaque cas : pas de panic, pas de signal, code de
sortie dans {0,2,3,4}, sortie JSON structurée (CLI), temps borné
(< 15 s par cas, mesuré). Un échec arrête le script en nommant le cas.

Usage : python3 scripts/fuzz.py [--bin CHEMIN] [--seed 20261220]
        [--out dist/fuzz/rapport-fuzz.json]
"""
import argparse
import copy
import json
import os
import random
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TIMEOUT = 15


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


class Fuzzer:
    def __init__(self, binary, seed):
        self.bin = str(binary)
        self.rng = random.Random(seed)
        self.seed = seed
        self.tmp = Path(tempfile.mkdtemp(prefix="pagette-fuzz-"))
        # L'exemple de base référence assets/banniere.png : le fournir, sinon
        # chaque audit échouerait en erreur moteur d'asset et masquerait le fuzz.
        (self.tmp / "assets").mkdir()
        shutil.copy(ROOT / "examples/assets/banniere.png", self.tmp / "assets/banniere.png")
        self.cases = 0
        self.by_category = {}
        self.by_exit = {}
        self.max_ms = 0
        self.max_case = None
        self.failures = []
        self.engine_errors = []

    def run_case(self, category, name, argv, stdin=None, expect_json=True):
        self.cases += 1
        t0 = time.time()
        try:
            p = subprocess.run(argv, input=stdin, capture_output=True, text=True,
                               timeout=TIMEOUT, cwd=self.tmp)
            code, out, err = p.returncode, p.stdout, p.stderr
        except subprocess.TimeoutExpired:
            self.failures.append(f"{category}/{name} : timeout > {TIMEOUT}s")
            return None
        ms = round((time.time() - t0) * 1000)
        if ms > self.max_ms:
            self.max_ms, self.max_case = ms, f"{category}/{name}"
        self.by_category[category] = self.by_category.get(category, 0) + 1
        self.by_exit[str(code)] = self.by_exit.get(str(code), 0) + 1
        if code == 4 and len(self.engine_errors) < 25:
            self.engine_errors.append(f"{category}/{name}")
        if code not in (0, 2, 3, 4):
            self.failures.append(f"{category}/{name} : exit {code} (signal/panic ?) {err[:300]}")
        if "panic" in err.lower() or "panicked" in out.lower():
            self.failures.append(f"{category}/{name} : panic détecté {err[:300]}")
        if expect_json and out.strip():
            try:
                return json.loads(out)
            except json.JSONDecodeError:
                self.failures.append(f"{category}/{name} : stdout non-JSON {out[:200]!r}")
        return None

    def write(self, name, content):
        p = self.tmp / name
        if not isinstance(content, (str, bytes)):
            # ascii : les surrogates isolés sont échappés, rejet structuré attendu
            p.write_text(json.dumps(content))
        elif isinstance(content, bytes):
            p.write_bytes(content)
        else:
            p.write_text(content)
        return str(p)

    def doc_case(self, category, name, doc, command="audit"):
        path = self.write("cas.json", doc)
        return self.run_case(category, name, [self.bin, command, path])

    # ---------------------------------------------------------- catégories
    def malformed_json(self, base_bytes, n=140):
        rng = self.rng
        for i in range(n):
            data = bytearray(base_bytes)
            mode = i % 5
            if mode == 0 and data:  # troncature
                data = data[: rng.randrange(len(data))]
            elif mode == 1:  # octets aléatoires
                for _ in range(rng.randrange(1, 40)):
                    if data:
                        data[rng.randrange(len(data))] = rng.randrange(256)
            elif mode == 2:  # insertion de bruit
                pos = rng.randrange(len(data) + 1)
                data[pos:pos] = bytes(rng.randrange(32, 127) for _ in range(rng.randrange(1, 60)))
            elif mode == 3:  # suppression d'un segment
                if len(data) > 100:
                    a = rng.randrange(len(data) - 50)
                    del data[a:a + rng.randrange(1, 50)]
            else:  # duplication d'un segment
                if len(data) > 100:
                    a = rng.randrange(len(data) - 50)
                    data[a:a] = data[a:a + rng.randrange(1, 50)]
            path = self.write("cas.json", bytes(data))
            cmd = "audit" if i % 4 == 0 else "validate"
            self.run_case("json-malforme", f"mutation-{i}-{cmd}", [self.bin, cmd, path])
        for j, raw in enumerate([b"", b"null", b"[]", b"42", b'"texte"', b"{" * 500,
                                 b"[" * 1000 + b"]" * 1000, b"\xff\xfe\x00\x01",
                                 b'{"schema":"pagette/0.1"}' * 100]):
            path = self.write("cas.json", raw)
            self.run_case("json-malforme", f"brut-{j}", [self.bin, "audit", path])

    def hostile_documents(self, base):
        rng = self.rng
        mutations = []
        def mut(name, fn):
            d = copy.deepcopy(base); fn(d); mutations.append((name, d))
        mut("schema-inconnu", lambda d: d.update(schema="autre/9.9"))
        mut("sections-chaine", lambda d: d.update(sections="non"))
        mut("theme-nombre", lambda d: d.update(theme=42))
        mut("marges-negatives", lambda d: d["page"].update(
            margins_mm={"top": -50, "right": 9999, "bottom": 0, "left": 0}))
        mut("page-inconnue", lambda d: d["page"].update(size="A0"))
        mut("bloc-sans-id", lambda d: d["sections"][0]["blocks"][0].pop("id", None))
        mut("ids-dupliques", lambda d: [b.update(id="meme") for b in d["sections"][0]["blocks"]])
        mut("type-inconnu", lambda d: d["sections"][0]["blocks"][0].update(type="video"))
        mut("niveau-99", lambda d: d["sections"][0]["blocks"][0].update(level=99))
        mut("tableau-ragged", lambda d: d["sections"][0]["blocks"].append(
            {"id": "t", "type": "table", "columns": [{"width": "10mm"}],
             "header": ["a", "b", "c"], "rows": [["x"], ["y", "z", "w", "v"]]}))
        mut("largeurs-absurdes", lambda d: d["sections"][0]["blocks"].append(
            {"id": "t", "type": "table",
             "columns": [{"width": w} for w in ["-5mm", "0mm", "99999mm", "abc", "1e9fr"]],
             "header": ["a"] * 5, "rows": [["x"] * 5]}))
        mut("image-sortante", lambda d: d["sections"][0]["blocks"].append(
            {"id": "i", "type": "image", "src": "../../etc/passwd", "alt": "x"}))
        mut("image-absolue", lambda d: d["sections"][0]["blocks"].append(
            {"id": "i", "type": "image", "src": "/etc/passwd", "alt": "x"}))
        mut("image-url", lambda d: d["sections"][0]["blocks"].append(
            {"id": "i", "type": "image", "src": "https://example.org/x.png", "alt": "x"}))
        mut("image-sans-alt", lambda d: d["sections"][0]["blocks"].append(
            {"id": "i", "type": "image", "src": "assets/banniere.png"}))
        mut("lien-javascript", lambda d: d["sections"][0]["blocks"].append(
            {"id": "p", "type": "paragraph",
             "runs": [{"text": "clic", "link": "javascript:alert(1)"}]}))
        mut("unicode-hostile", lambda d: d["sections"][0]["blocks"].append(
            {"id": "p", "type": "paragraph", "runs": [{"text":
             "RTL \u202e inversion \u0000 contrôle \ud800 emoji 😀\U0001f600 combinant e\u0301\u0301\u0301 " * 20}]}))
        mut("couleurs-invalides", lambda d: d.update(theme={
            "name": "rapport", "accent": "rouge", "text": "#zzzzzz", "muted": "#12345"}))
        mut("police-absente", lambda d: d.update(theme={"name": "rapport", "font": "Police Inexistante XYZ"}))
        mut("glyphes-absents", lambda d: d["sections"][0]["blocks"].append(
            {"id": "p", "type": "paragraph", "runs": [{"text": "漢字漢字 " * 30}]}))
        # imbrications profondes : colonnes dans colonnes, listes profondes
        deep = {"id": "feuille", "type": "paragraph", "runs": [{"text": "fond"}]}
        for k in range(60):
            deep = {"id": f"col-{k}", "type": "columns", "count": 2, "blocks": [deep]}
        mut("colonnes-60-niveaux", lambda d: d["sections"][0]["blocks"].append(deep))
        item = {"text": "fond"}
        for _ in range(60):
            item = {"text": "niveau", "items": [item]}
        mut("liste-60-niveaux", lambda d: d["sections"][0]["blocks"].append(
            {"id": "l", "type": "list", "items": [item]}))
        # mutations aléatoires de types sur des chemins du document
        paths = []
        def collect(o, p=()):
            if isinstance(o, dict):
                for k, v in o.items():
                    paths.append(p + (k,)); collect(v, p + (k,))
            elif isinstance(o, list):
                for i, v in enumerate(o[:6]):
                    paths.append(p + (i,)); collect(v, p + (i,))
        collect(base)
        junk = [None, True, 0, -1, 1e308, "", "x" * 5000, [], {}, [None] * 50]
        for i in range(90):
            d = copy.deepcopy(base)
            for _ in range(rng.randrange(1, 5)):
                path = rng.choice(paths)
                try:
                    node = d
                    for step in path[:-1]:
                        node = node[step]
                    node[path[-1]] = copy.deepcopy(rng.choice(junk))
                except (KeyError, IndexError, TypeError):
                    pass
            mutations.append((f"types-aleatoires-{i}", d))
        for name, d in mutations:
            self.doc_case("documents-hostiles", name, d,
                          command="audit" if rng.random() < 0.5 else "validate")

    def invalid_patches(self, base):
        doc = self.write("base.json", base)
        rng = self.rng
        patches = [
            [], {}, [{"op": "inconnue"}], [{"op": "delete_block"}],
            [{"op": "delete_block", "block": "inexistant"}],
            [{"op": "insert_block", "block": {"id": "x", "type": "paragraph", "runs": [{"text": "y"}]}}] * 50,
            [{"op": "set_table_column_width", "block": "tab", "column": 99, "width": "-1mm"}],
            [{"op": "replace_text", "block": "p1", "find": "", "replace": "z" * 10000}],
            [{"op": "set_theme", "theme": {"name": "rapport", "accent": "pas-une-couleur"}}],
            [{"op": "move_block", "block": "titre", "to_section": "inexistante"}],
            "pas-un-tableau", 42, None, [{"op": None}], [None] * 100,
        ]
        for i in range(60):
            ops = []
            for _ in range(rng.randrange(1, 8)):
                ops.append({"op": rng.choice(["delete_block", "update_block", "insert_block",
                                               "set_page", "replace_text", "???"]),
                            "block": rng.choice(["titre", "inexistant", "", None, 42]),
                            "width": rng.choice(["10mm", "-3mm", "abc", None]),
                            "column": rng.choice([0, -1, 999, "x"])})
            patches.append(ops)
        for i, patch in enumerate(patches):
            path = self.write("patch.json", patch)
            for extra in ([], ["--dry-run"], ["--permissive"]):
                if extra and i % 3:
                    continue
                self.run_case("patches-invalides", f"patch-{i}{''.join(extra)}",
                              [self.bin, "apply", doc, path, "--dry-run"] if not extra
                              else [self.bin, "apply", doc, path] + extra)

    def hostile_merge(self):
        template = json.loads((ROOT / "corpus/devis-facture.json").read_text())
        tpath = self.write("modele.json", template)
        record_sets = [
            [], {}, [{}], [None], ["texte"], [{"client": 42, "quantite": "beaucoup"}],
            [{"id": f"r{i}", "client": "X", "numero": "N", "prestation": "P",
              "quantite": 1, "prix_unitaire": 100, "echeance": "2027-01-01"}
             for i in range(201)],
            [{"id": "gros", "client": "x" * 10001, "numero": "N", "prestation": "P",
              "quantite": 1, "prix_unitaire": 100, "echeance": "2027-01-01"}],
            [{"id": "negatif", "client": "X", "numero": "N", "prestation": "P",
              "quantite": -5, "prix_unitaire": -100, "remise": 99, "echeance": "pas-une-date"}],
            [{"id": "../evasion", "client": "X", "numero": "N", "prestation": "P",
              "quantite": 1, "prix_unitaire": 100, "echeance": "2027-01-01"}],
            [{"id": "formule", "client": "=cmd|' /C calc'!A0", "numero": "N",
              "prestation": "{{client}} {{inconnu}}", "quantite": 1e308,
              "prix_unitaire": 1e308, "echeance": "2027-13-45"}],
        ]
        for i, records in enumerate(record_sets):
            path = self.write("enregistrements.json", records)
            self.run_case("publipostage-hostile", f"json-{i}",
                          [self.bin, "merge", tpath, path, "--to", "json",
                           "--out", str(self.tmp / "fusion")])
        csv_cases = [
            "", "a;b;c\n1;2", 'id;client\n"x;y', "id,client\n" + "x," * 5000,
            "id;client;numero;prestation;quantite;prix_unitaire;echeance\n"
            "r1;X;N;P;pas-un-nombre;abc;demain\n",
            "\x00\x01\x02;client\n\x00;X\n",
            "id;client\n" + "\n".join(f"r{i};Client {i}" for i in range(300)),
        ]
        for i, csv in enumerate(csv_cases):
            path = self.write("enregistrements.csv", csv)
            self.run_case("publipostage-hostile", f"csv-{i}",
                          [self.bin, "merge", tpath, path, "--to", "json",
                           "--out", str(self.tmp / "fusion")])
        # expressions hostiles dans le modèle
        for i, expr in enumerate(["1/0", "quantite * prix_unitaire * quantite * prix_unitaire",
                                  "(" * 200 + "1" + ")" * 200, "inconnu + 1",
                                  "round(1e308 * 1e308)", "quantite ** quantite",
                                  "a" * 5000, "1; DROP TABLE", "{{quantite}}"]):
            d = copy.deepcopy(template)
            for v in d["variables"]:
                if v["name"] == "total":
                    v["expression"] = expr
            self.doc_case("publipostage-hostile", f"expression-{i}", d)

    def extreme_documents(self):
        def big_doc(n_blocks, text="Paragraphe de remplissage mesuré. " * 4):
            return {"schema": "pagette/0.1", "id": "extreme",
                    "metadata": {"title": "Extrême", "lang": "fr"}, "theme": "rapport",
                    "sections": [{"id": "corps", "blocks": [
                        {"id": f"p{i}", "type": "paragraph", "runs": [{"text": text}]}
                        for i in range(n_blocks)]}]}
        self.doc_case("documents-extremes", "5000-blocs", big_doc(5000))
        self.doc_case("documents-extremes", "5001-blocs-budget", big_doc(5001))
        self.doc_case("documents-extremes", "mot-100k", big_doc(1, "x" * 100_000))
        self.doc_case("documents-extremes", "texte-1mio", big_doc(20, "mot " * 12_500))
        table = {"schema": "pagette/0.1", "id": "gros-tableau",
                 "metadata": {"title": "Gros tableau", "lang": "fr"}, "theme": "rapport",
                 "sections": [{"id": "corps", "blocks": [
                     {"id": "t", "type": "table",
                      "columns": [{"width": "1fr"}] * 12,
                      "header": [f"C{i}" for i in range(12)],
                      "rows": [[f"cellule {r}-{c}" for c in range(12)] for r in range(300)]}]}]}
        self.doc_case("documents-extremes", "tableau-300x12", table)
        many_vars = {"schema": "pagette/0.1", "id": "variables",
                     "metadata": {"title": "Variables", "lang": "fr"}, "theme": "rapport",
                     "variables": [{"name": f"v{i}", "type": "integer", "default": i}
                                   for i in range(201)],
                     "sections": [{"id": "corps", "blocks": [
                         {"id": "p", "type": "paragraph", "runs": [{"text": "{{v0}}"}]}]}]}
        self.doc_case("documents-extremes", "201-variables", many_vars)
        # JSON > budget 8 Mio : refus structuré, pas de lecture géante
        huge = self.write("enorme.json", b'{"schema":"pagette/0.1","pad":"' + b"x" * (9 * 1024 * 1024) + b'"}')
        self.run_case("documents-extremes", "json-9mio", [self.bin, "validate", huge])

    def mcp_garbage(self):
        lines = ["", "pas du json", "{", '{"jsonrpc":"2.0"}',
                 '{"jsonrpc":"2.0","id":1,"method":"inconnue","params":{}}',
                 '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"document_audit","arguments":{"document":42}}}',
                 '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"document_audit","arguments":{"path":"../../etc/passwd"}}}',
                 "x" * 100_000]
        self.run_case("mcp-malforme", "lignes", [self.bin, "mcp", "--root", str(self.tmp)],
                      stdin="\n".join(lines) + "\n", expect_json=False)

    def report(self):
        return {
            "seed": self.seed, "cases": self.cases,
            "by_category": self.by_category, "by_exit": self.by_exit,
            "max_case_ms": self.max_ms, "max_case": self.max_case,
            "timeout_per_case_s": TIMEOUT,
            "engine_error_cases_sample": self.engine_errors,
            "failures": self.failures, "ok": not self.failures,
        }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin")
    ap.add_argument("--seed", type=int, default=20261220)
    ap.add_argument("--out", default=str(ROOT / "dist/fuzz/rapport-fuzz.json"))
    args = ap.parse_args()
    f = Fuzzer(find_bin(args.bin), args.seed)
    base = json.loads((ROOT / "examples/exemple-complet.json").read_text())
    base_bytes = (ROOT / "examples/exemple-complet.json").read_bytes()
    t0 = time.time()
    f.malformed_json(base_bytes)
    f.hostile_documents(base)
    f.invalid_patches(base)
    f.hostile_merge()
    f.extreme_documents()
    f.mcp_garbage()
    report = f.report()
    report["total_s"] = round(time.time() - t0, 1)
    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    print(json.dumps(report, indent=2, ensure_ascii=False))
    if report["failures"]:
        print("ÉCHECS FUZZ :", *report["failures"], sep="\n", file=sys.stderr)
        return 1
    print(f"fuzz OK : {report['cases']} cas, max {report['max_case_ms']} ms "
          f"({report['max_case']}), aucun panic", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
