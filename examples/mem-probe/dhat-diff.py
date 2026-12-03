"""Compares the bytes live at the end of two dhat-heap.json runs of one scene
that differ only in how many rounds they ran (MEM_PROBE_ROUNDS), grouped by
allocation site: a site whose end bytes grow with the rounds is what keeps
memory from views already torn down.

    python3 -I examples/mem-probe/dhat-diff.py FEW.json MANY.json [N] [DEPTH]

DEPTH (default 3) is how many rinch frames name a site.
"""
import collections
import json
import re
import sys

n = int(sys.argv[3]) if len(sys.argv) > 3 else 30
depth = int(sys.argv[4]) if len(sys.argv) > 4 else 3


def parse(frame):
    m = re.match(r"^(?:0x[0-9a-f]+: )?(.*?)(?: \((.*)\))?$", frame)
    return m.group(1), m.group(2) or ""


def site(frames, pp):
    """What was allocated and the first DEPTH frames inside rinch."""
    what, where = None, []
    for i in pp["fs"]:
        func, path = parse(frames[i])
        if what is None:
            t = re.search(r"<([a-z_]+::[A-Za-z_:]+)", func)
            if t and not re.match(r"(alloc|core|std)::", t.group(1)):
                what = t.group(1).split("<")[0]
        if "rinch" in path and "mem-probe" not in path:
            short = path.split("/src/")[0].rsplit("/", 1)[-1] + "/" + path.split("/src/")[-1]
            where.append(f"{func.rsplit('::', 1)[-1][:40]} ({short})")
            if len(where) == depth:
                break
    return f"{what or '?'}\n      " + "\n      <- ".join(where or ["?"])


def end_bytes(path):
    data = json.load(open(path))
    by = collections.Counter()
    blocks = collections.Counter()
    for pp in data["pps"]:
        s = site(data["ftbl"], pp)
        by[s] += pp.get("eb", 0)
        blocks[s] += pp.get("ebk", 0)
    return by, blocks


few, few_k = end_bytes(sys.argv[1])
many, many_k = end_bytes(sys.argv[2])
growth = collections.Counter({s: many[s] - few[s] for s in set(few) | set(many)})
total = sum(many.values()) - sum(few.values())
print(f"end heap {sum(few.values()) / 2**20:.1f} -> {sum(many.values()) / 2**20:.1f} MiB (+{total / 2**20:.2f})\n")
for s, b in growth.most_common(n):
    if b < 16 * 1024:
        break
    print(f"{b / 2**10:9.0f} KiB  +{many_k[s] - few_k[s]:6d} blocks  {s}")
