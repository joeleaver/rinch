#!/usr/bin/env python3
"""Refuse generated Rust code that names the folder it was built in.

A build script that writes its absolute OUT_DIR into the code it generates
gives that crate a different source in every worktree, so a compiler cache
misses for it and for every crate above it (#3946: vello, rinch-dom, rinch).
Generated code names a file beside it with `env!("OUT_DIR")`, or relatively.

Reads cargo's JSON messages, whose `build-script-executed` lines name each
OUT_DIR this build used: a stale one left in `target/` by a restored cache is
not looked at.

    cargo clippy --workspace --all-targets --message-format json | generated_paths.py
"""

import json
import os
import sys


def out_dirs(lines):
    """(package id, OUT_DIR) of each build script run cargo reports."""
    found = set()
    for line in lines:
        if not line.startswith("{"):
            continue
        message = json.loads(line)
        if message.get("reason") == "build-script-executed":
            found.add((message["package_id"], message["out_dir"]))
    return sorted(found)


def build_root(out_dir):
    """The folder of the build an OUT_DIR belongs to: `…/build/<unit>/out`
    without its last three parts and the profile's."""
    root = out_dir
    for _ in range(4):
        root = os.path.dirname(root)
    return root


def missing(dirs):
    """The packages whose OUT_DIR is not there: read as one with no files, it
    would pass."""
    return [f"{package}: {out_dir}" for package, out_dir in dirs if not os.path.isdir(out_dir)]


def problems(dirs, checkout):
    found = []
    for package, out_dir in dirs:
        needles = {n.encode() for n in (build_root(out_dir), checkout)}
        for base, _, files in os.walk(out_dir):
            for name in sorted(files):
                path = os.path.join(base, name)
                if not name.endswith(".rs") or os.path.islink(path):
                    continue
                with open(path, "rb") as f:
                    text = f.read()
                if any(n in text for n in needles):
                    found.append(f"{package}: {os.path.relpath(path, out_dir)}")
    return found


def main():
    dirs = out_dirs(sys.stdin)
    if not dirs:
        print("::error::cargo reported no build script: the check proves nothing")
        return 1
    gone = missing(dirs)
    for p in gone:
        print(f"::error::an OUT_DIR cargo reported does not exist: {p}")
    if gone:
        return 1
    found = problems(dirs, os.getcwd())
    for p in found:
        print(f"::error::generated code names the folder it was built in: {p}")
    if found:
        print('Write `env!("OUT_DIR")` or a relative path into the generated code '
              '(docs/internals/ci.md, "Builds that do not depend on their folder").')
        return 1
    print(f"{len(dirs)} build scripts' generated code names no build folder")
    return 0


if __name__ == "__main__":
    sys.exit(main())
