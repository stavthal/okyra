#!/usr/bin/env python3
"""Writes THIRD-PARTY-NOTICES for the shipped okyra binary.

Walks the normal (linked) dependency graph of the `okyra` package for every
release target, picks one licence per crate where the crate offers a choice,
and copies that licence text plus any NOTICE file from the crate source.
Identical texts are printed once with the list of crates that use them.

Run from anywhere: python3 -I scripts/third-party-notices.py
Needs cargo and the crate sources (cargo fetch fills the registry).
"""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "THIRD-PARTY-NOTICES"
EXTRA = Path(__file__).resolve().parent / "notices"
TARGETS = [
    "aarch64-apple-darwin",
    "x86_64-unknown-linux-musl",
    "aarch64-unknown-linux-musl",
]

# Where a crate offers several licences, the first one listed here is used.
PREFERENCE = ["MIT", "Apache-2.0", "BSD-3-Clause", "Unicode-3.0", "Unlicense"]

# File name hints for each licence, matched against the crate's own files.
FILE_HINTS = {
    "MIT": ["MIT"],
    "Apache-2.0": ["APACHE"],
    "BSD-3-Clause": ["BSD"],
    "Unicode-3.0": ["UNICODE"],
    "Unlicense": ["UNLICENSE"],
}

# Crates published without their licence file: the text copied from the
# upstream repository, by (repository, licence).
UPSTREAM_TEXT = {
    ("https://github.com/madsmtm/objc2", "MIT"): "objc2-LICENSE-MIT",
    ("https://gitlab.redox-os.org/redox-os/seahash", "MIT"): "seahash-LICENSE-MIT",
    ("https://github.com/google/flatbuffers", "Apache-2.0"): "flatbuffers-LICENSE-APACHE",
    # The standard MPL-2.0 text, as adblock ships it.
    ("https://github.com/servo/stylo", "MPL-2.0"): "MPL-2.0.txt",
    # ring ships one LICENSE that covers both of its licences.
    ("https://github.com/briansmith/ring", "Apache-2.0"): "ring-LICENSE",
    ("https://github.com/briansmith/ring", "ISC"): "ring-LICENSE",
}

LICENCE_FILE = re.compile(r"^(LICEN[CS]E|COPYING|UNLICENSE)", re.I)
NOTICE_FILE = re.compile(r"^NOTICE", re.I)


def cargo(*args):
    return subprocess.run(["cargo", *args], cwd=ROOT, check=True, capture_output=True, text=True).stdout


def shipped_packages():
    """Every package linked into okyra on any release target, minus the workspace.

    cargo tree resolves features as `cargo build -p okyra` does, so crates only
    the issuer tool turns on stay out. Build and dev dependencies never ship.
    """
    linked = set()
    for target in TARGETS:
        tree = cargo("tree", "--locked", "-p", "okyra", "-e", "normal", "--target", target,
                     "--prefix", "none", "--format", "{p}")
        for line in tree.splitlines():
            name, version = line.split()[:2]
            linked.add((name, version.lstrip("v")))
    meta = json.loads(cargo("metadata", "--format-version", "1", "--locked"))
    workspace = set(meta["workspace_members"])
    return sorted(
        (p for p in meta["packages"] if (p["name"], p["version"]) in linked and p["id"] not in workspace),
        key=lambda p: (p["name"], p["version"]),
    )


def elect(expression):
    """Licences we rely on: one per AND term, the preferred one of each OR."""
    chosen = []
    for term in re.split(r"\s+AND\s+", expression):
        options = [o.strip(" ()") for o in re.split(r"\s+OR\s+|/", term.strip(" ()"))]
        options = [o for o in options if o]
        ranked = [o for o in PREFERENCE if o in options]
        chosen.append(ranked[0] if ranked else options[0])
    return chosen


def licence_text(root, licence, only_one):
    files = sorted(f for f in root.iterdir() if f.is_file() and LICENCE_FILE.match(f.name))
    for hint in FILE_HINTS.get(licence, [licence.upper()]):
        for f in files:
            if hint in f.name.upper():
                return f
    # A crate under a single licence often ships one plain LICENSE file.
    plain = [f for f in files if not any(h in f.name.upper() for hs in FILE_HINTS.values() for h in hs)]
    if only_one and len(plain) == 1:
        return plain[0]
    return None


def normalise(text):
    return re.sub(r"\s+", " ", text).strip()


def main():
    groups = {}  # normalised text -> [heading, text, [crate ids]]
    rows, missing = [], []

    def add(heading, text, user):
        key = normalise(text)
        groups.setdefault(key, [heading, text.strip(), []])[2].append(user)

    for pkg in shipped_packages():
        name = f"{pkg['name']} {pkg['version']}"
        expression = pkg.get("license") or ""
        root = Path(pkg["manifest_path"]).parent
        chosen = elect(expression)
        rows.append(f"{name:<36} {expression}  (used: {' AND '.join(chosen)})")
        for licence in chosen:
            path = licence_text(root, licence, only_one=len(chosen) == 1)
            if path is None and (pkg.get("repository"), licence) in UPSTREAM_TEXT:
                path = EXTRA / UPSTREAM_TEXT[(pkg.get("repository"), licence)]
            if path is None:
                missing.append(f"{name}: no {licence} file")
                continue
            add(licence, path.read_text(encoding="utf-8", errors="replace"), name)
        for notice in sorted(f for f in root.iterdir() if f.is_file() and NOTICE_FILE.match(f.name)):
            add(f"NOTICE of {pkg['name']}", notice.read_text(encoding="utf-8", errors="replace"), name)

    if missing:
        sys.exit("licence text not found:\n  " + "\n  ".join(missing))

    # Linked into every binary but not a crates.io dependency.
    add("MIT", (EXTRA / "rust-LICENSE-MIT").read_text(), "Rust standard library (std, core, alloc and their bundled crates)")
    add("MIT", (EXTRA / "musl-COPYRIGHT").read_text(), "musl libc 1.2.5 (Linux builds, statically linked)")

    lines = [
        "THIRD PARTY NOTICES FOR OKYRA",
        "",
        "The okyra binary includes the open source software listed below. Each",
        "component is used under the licence named here; where a component offers",
        "a choice of licences, the one marked \"used\" is the one relied on. The full",
        "licence texts, copyright notices and NOTICE files follow.",
        "",
        "Generated by scripts/third-party-notices.py from Cargo.lock. Do not edit.",
        "",
        "COMPONENTS",
        "",
        *rows,
        "Rust standard library                MIT OR Apache-2.0  (used: MIT)",
        "musl libc 1.2.5 (Linux builds only)  MIT",
        "",
    ]
    for heading, text, users in groups.values():
        lines += [
            "=" * 78,
            heading,
            "Used by: " + ", ".join(users),
            "=" * 78,
            "",
            text,
            "",
        ]
    OUT.write_text("\n".join(lines))
    print(f"wrote {OUT.relative_to(ROOT)}: {len(rows)} crates, {len(groups)} texts")


if __name__ == "__main__":
    main()
