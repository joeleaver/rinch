#!/usr/bin/env python3
"""Tables of run.sh's samples (docs/design/shared-library.md).

    summary.py OUTDIR

For each renderer, layout and N: the apps' PSS + SwapPss summed (the
system's total for them), the same for one app (the mean over the N apps),
split into file backed and anonymous (anon + shmem + swap), then rinch's own
code (the executable, `librinch_dylib.so`, `libstd-*.so`) split into its
clean pages (PSS less private dirty: what sharing divides) and the private
dirty pages relocation wrote. MiB; each cell is the spread (min–max) over
the runs.

Swap is counted because the machine swaps: on a loaded run half of an app's
anonymous pages can be out, which PSS alone would read as a saving. A file
page under pressure is dropped rather than swapped and shows nowhere, so the
file-backed column can only read low, never high.
"""

import glob
import json
import os
import re
import sys
from collections import defaultdict

NAME = re.compile(r"(software|gpu)-(.+)-n(\d+)-r(\d+)\.json$")


def rinch_code(files):
    """(clean PSS, private dirty) in KiB of rinch's own code in one app: the
    exe, the dylib, libstd."""
    clean = dirty = 0
    for path, v in files.items():
        base = os.path.basename(path)
        if "mem-probe" in base or "hello-rinch-dom" in base or base.startswith("librinch_dylib") or base.startswith("libstd-"):
            clean += v["Pss"] - v["Private_Dirty"]
            # A relocated page swapped out is still this process's own.
            dirty += v["Private_Dirty"] + v.get("Swap", 0)
    return clean, dirty


def spread(values):
    lo, hi = min(values) / 1024, max(values) / 1024
    return f"{lo:.1f}" if abs(hi - lo) < 0.05 else f"{lo:.1f}–{hi:.1f}"


def main():
    rows = defaultdict(lambda: defaultdict(list))
    for path in glob.glob(os.path.join(sys.argv[1], "*.json")):
        m = NAME.search(os.path.basename(path))
        if not m:
            continue
        renderer, layout, n = m.group(1), m.group(2), int(m.group(3))
        with open(path) as f:
            apps = json.load(f)["apps"]
        cell = rows[(renderer, layout, n)]
        n_apps = len(apps)
        pss = [a["rollup"]["Pss"] + a["rollup"].get("SwapPss", 0) for a in apps]
        file_pss = [a["rollup"].get("Pss_File", 0) for a in apps]
        code = [rinch_code(a["files"]) for a in apps]
        cell["total"].append(sum(pss))
        cell["app"].append(sum(pss) / n_apps)
        cell["file"].append(sum(file_pss) / n_apps)
        cell["anon"].append((sum(pss) - sum(file_pss)) / n_apps)
        cell["code"].append(sum(c for c, _ in code) / n_apps)
        cell["reloc"].append(sum(d for _, d in code) / n_apps)
    print("| renderer | layout | N | total | per app | file-backed | anon+swap | rinch code, clean | rinch code, relocated | runs |")
    print("|---|---|---|---|---|---|---|---|---|---|")
    order = {"static-copies": 0, "static-mix": 1, "dylib": 2, "dylib-mix": 3, "static-same": 4}
    for key in sorted(rows, key=lambda k: (k[0] != "software", order.get(k[1], 9), k[2])):
        c = rows[key]
        print(f"| {key[0]} | {key[1]} | {key[2]} | {spread(c['total'])} | {spread(c['app'])} | "
              f"{spread(c['file'])} | {spread(c['anon'])} | {spread(c['code'])} | "
              f"{spread(c['reloc'])} | {len(c['total'])} |")


if __name__ == "__main__":
    main()
