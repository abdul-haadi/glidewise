"""Rename what people see from Freefall to Glidewise. Safe to run again.

Glidewise is built from Freefall (MIT, https://github.com/walidboulanouar/freefall).
Run this after merging upstream changes so new text gets the same names:

    git fetch upstream && git merge upstream/main
    python scripts/rebrand.py --repo abdul-haadi/glidewise
    git add -A && git commit -m "Rebrand upstream changes"

What it changes, in every tracked text file except the ones in KEEP:
  * the product name (Freefall, FREEFALL_ settings), the settings and data
    folders, the Windows credential names and the app identifier
  * the GitHub repo that update checks and links point to (--repo)
  * the installer's upgrade and component IDs, so Glidewise never upgrades
    or removes an installed Freefall
  * file and folder names that carry the product name

What it leaves alone, on purpose: the Python package `freefall`, the Rust
crates `freefall-*` and the protocol name. Those are internal; keeping them
makes upstream merges far easier. LICENSE keeps the original copyright line,
as the MIT license requires.
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
UPSTREAM_REPO = "walidboulanouar/freefall"

# Files whose text this script never touches.
KEEP = {"LICENSE", "NOTICE.md", "README.md", "scripts/rebrand.py"}

# Installer IDs: a new product must not share Freefall's.
GUIDS = {
    "8CE23E8A-4ACA-422D-93C7-FC73103F1D20": "E530C064-4570-4519-BB1C-C0D76C657655",  # UpgradeCode
    "5B0D6E43-2C55-4B7A-9E0E-4C1E8F0B9A21": "8152E478-6215-4F17-918D-586182EF8C97",  # PathEntry
    "0E4B8F36-6C1F-4D7B-9A55-2B7B0F3C9D11": "8D21BC44-DC1F-496A-94FB-D032E42C887B",  # StartMenuShortcut
}


def rules(repo: str) -> list[tuple[re.Pattern[str], str]]:
    return [
        # Links and the update feed: upstream repo -> this repo.
        (re.compile(re.escape(UPSTREAM_REPO), re.I), repo),
        # Credential names and the app identifier.
        (re.compile(r"ai\.freefall\.app"), "ai.glidewise.app"),
        # The data folder in the user's home (~/.freefall, %USERPROFILE%\.freefall).
        (re.compile(r"(?<=[~/\\\"' `(])\.freefall(?![A-Za-z0-9_])"), ".glidewise"),
        # The signed update manifest's file name.
        (re.compile(r"freefall-update\.json"), "glidewise-update.json"),
        # Log lines people read.
        (re.compile(r"([\"'])freefall: "), r"\1glidewise: "),
        # The product name and its settings.
        (re.compile(r"FREEFALL"), "GLIDEWISE"),
        (re.compile(r"Freefall"), "Glidewise"),
        *[(re.compile(old, re.I), new) for old, new in GUIDS.items()],
    ]


def tracked() -> list[str]:
    out = subprocess.run(["git", "ls-files", "-z"], cwd=ROOT, check=True, capture_output=True).stdout
    return [p for p in out.decode("utf-8").split("\0") if p]


def rename_paths(dry: bool) -> int:
    """git mv every tracked path whose name carries the product name, deepest first."""
    moved = 0
    for path in sorted({p for p in tracked() if "Freefall" in p}, key=lambda p: -p.count("/")):
        new = path.replace("Freefall", "Glidewise")
        if new == path or path in KEEP:
            continue
        moved += 1
        if not dry:
            (ROOT / new).parent.mkdir(parents=True, exist_ok=True)
            subprocess.run(["git", "mv", "-k", path, new], cwd=ROOT, check=True)
    return moved


def rewrite(repo: str, dry: bool) -> tuple[int, int]:
    files = hits = 0
    rs = rules(repo)
    for rel in tracked():
        if rel in KEEP:
            continue
        p = ROOT / rel
        try:
            raw = p.read_bytes()
        except OSError:
            continue
        if b"\0" in raw[:8192]:
            continue  # binary
        try:
            text = raw.decode("utf-8")
        except UnicodeDecodeError:
            continue
        new = text
        n = 0
        for pat, rep in rs:
            new, k = pat.subn(rep, new)
            n += k
        if new != text:
            files += 1
            hits += n
            if not dry:
                # newline="" keeps each file's own line endings.
                with open(p, "w", encoding="utf-8", newline="") as f:
                    f.write(new)
    return files, hits


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--repo", default="abdul-haadi/glidewise", help="GitHub owner/name of this repo")
    ap.add_argument("--dry-run", action="store_true", help="count changes without writing")
    a = ap.parse_args()
    if not re.fullmatch(r"[A-Za-z0-9-]+/[A-Za-z0-9._-]+", a.repo):
        ap.error("--repo must look like owner/name")
    moved = rename_paths(a.dry_run)
    files, hits = rewrite(a.repo, a.dry_run)
    verb = "would change" if a.dry_run else "changed"
    print(f"{verb}: {moved} paths renamed, {hits} replacements in {files} files")
    return 0


if __name__ == "__main__":
    sys.exit(main())
