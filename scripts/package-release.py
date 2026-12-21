#!/usr/bin/env python3
"""Empaquette une archive de distribution pagette (M5).

Partagé par la release locale (scripts/release-local.sh) et le workflow
GitHub Actions de release (.github/workflows/release.yml, préparé mais
inactif sans dépôt) : même contenu, mêmes empreintes, quel que soit l'OS.

Contenu : binaire, SKILL.md, README.md, LICENSE, corpus/, examples/,
docs/DIAGNOSTICS.md, notes de release, SBOM si fourni.
Archive .tar.gz (Linux/macOS) ou .zip (Windows), plus fichier .sha256.

Usage : python3 scripts/package-release.py --binary CHEMIN
        --version 0.1.0 --target x86_64-unknown-linux-gnu
        --out-dir dist/release [--sbom dist/sbom.cdx.json]
"""
import argparse
import gzip
import hashlib
import io
import shutil
import tarfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FILES = ["SKILL.md", "README.md", "LICENSE", "docs/DIAGNOSTICS.md",
         "docs/RELEASE-NOTES-v0.1.md"]
DIRS = ["corpus", "examples"]


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", required=True)
    ap.add_argument("--version", required=True)
    ap.add_argument("--target", required=True)
    ap.add_argument("--out-dir", default=str(ROOT / "dist/release"))
    ap.add_argument("--sbom")
    args = ap.parse_args()

    binary = Path(args.binary)
    assert binary.exists(), f"binaire introuvable : {binary}"
    name = f"pagette-{args.version}-{args.target}"
    out = Path(args.out_dir)
    stage = out / name
    if stage.exists():
        shutil.rmtree(stage)
    stage.mkdir(parents=True)

    exe = "pagette.exe" if "windows" in args.target else "pagette"
    shutil.copy2(binary, stage / exe)
    (stage / exe).chmod(0o755)
    for rel in FILES:
        src = ROOT / rel
        assert src.exists(), f"fichier de distribution manquant : {rel}"
        dest = stage / Path(rel).name
        shutil.copy2(src, dest)
    for rel in DIRS:
        shutil.copytree(ROOT / rel, stage / rel)
    if args.sbom:
        assert Path(args.sbom).exists(), f"SBOM introuvable : {args.sbom}"
        shutil.copy2(args.sbom, stage / "sbom.cdx.json")

    members = sorted(p for p in stage.rglob("*") if p.is_file())
    if "windows" in args.target:
        archive = out / f"{name}.zip"
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
            for p in members:
                z.write(p, f"{name}/{p.relative_to(stage)}")
    else:
        archive = out / f"{name}.tar.gz"
        with open(archive, "wb") as raw:
            with gzip.GzipFile(filename="", mode="wb", fileobj=raw, mtime=0) as gz:
                with tarfile.open(fileobj=gz, mode="w") as tar:
                    for p in members:
                        info = tar.gettarinfo(str(p), f"{name}/{p.relative_to(stage)}")
                        info.mtime = 0
                        info.uid = info.gid = 0
                        info.uname = info.gname = ""
                        with open(p, "rb") as f:
                            tar.addfile(info, f)
    digest = sha256(archive)
    (out / f"{archive.name}.sha256").write_text(f"{digest}  {archive.name}\n")
    print(f"archive : {archive} ({archive.stat().st_size} octets)")
    print(f"sha256  : {digest}")
    print(f"binaire : {exe} sha256 {sha256(stage / exe)} "
          f"({(stage / exe).stat().st_size} octets)")
    print(f"contenu : {len(members)} fichiers")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
