#!/usr/bin/env python3
"""Bump the app version everywhere at once:  python3 store/bump-version.py 0.2.0

Updates package.json, package-lock.json, src-tauri/tauri.conf.json, src-tauri/Cargo.toml
and the pc-remote entry in Cargo.lock. Every Store upload needs a higher version than the last.
"""
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def sub_once(text: str, pattern: str, repl: str, what: str) -> str:
    new, n = re.subn(pattern, repl, text, count=1, flags=re.S)
    if n != 1:
        raise SystemExit(f"could not update version in {what}")
    return new


def main() -> None:
    if len(sys.argv) != 2 or not re.fullmatch(r"\d+\.\d+\.\d+", sys.argv[1]):
        sys.exit("usage: bump-version.py X.Y.Z")
    v = sys.argv[1]

    p = ROOT / "package.json"
    p.write_text(sub_once(p.read_text(), r'("version":\s*")[^"]+(")', rf"\g<1>{v}\g<2>", "package.json"))

    p = ROOT / "package-lock.json"
    if p.exists():
        data = json.loads(p.read_text())
        data["version"] = v
        if "" in data.get("packages", {}):
            data["packages"][""]["version"] = v
        p.write_text(json.dumps(data, indent=2) + "\n")

    p = ROOT / "src-tauri/tauri.conf.json"
    p.write_text(sub_once(p.read_text(), r'("version":\s*")[^"]+(")', rf"\g<1>{v}\g<2>", "tauri.conf.json"))

    p = ROOT / "src-tauri/Cargo.toml"
    p.write_text(sub_once(p.read_text(), r'(\[package\].*?\nversion\s*=\s*")[^"]+(")', rf"\g<1>{v}\g<2>", "Cargo.toml"))

    p = ROOT / "Cargo.lock"
    if p.exists():
        p.write_text(sub_once(p.read_text(), r'(name = "pc-remote"\nversion = ")[^"]+(")', rf"\g<1>{v}\g<2>", "Cargo.lock"))

    print(f"Version is now {v} (MSIX version {v}.0)")


if __name__ == "__main__":
    main()
