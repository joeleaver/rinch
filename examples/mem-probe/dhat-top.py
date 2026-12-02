"""Lists the allocation sites of a dhat-heap.json that held the most bytes
at the heap's peak (tgmax) and at the end (eb), grouped by the first frame
inside rinch or a named dependency, so each row names an owner.

    python3 -I examples/mem-probe/dhat-top.py dhat-heap.json [N]
"""
import collections
import json
import re
import sys

data = json.load(open(sys.argv[1]))
n = int(sys.argv[2]) if len(sys.argv) > 2 else 30
frames = data["ftbl"]
SKIP = re.compile(r"alloc::|core::|std::|hashbrown::|dhat::|__rust|<alloc|<core|<std|smallvec::|mem_probe::alloc|\[root\]")


def owner(pp):
    """The first frames that are not allocator plumbing: up to three, joined."""
    out = []
    for i in pp["fs"]:
        f = frames[i]
        name = re.sub(r"^0x[0-9a-f]+: ", "", f)
        name = re.sub(r" \(.*\)$", "", name)
        if SKIP.search(name):
            continue
        out.append(name[:110])
        if len(out) == 3:
            break
    return " <- ".join(out) or "?"


def table(key, title):
    by = collections.Counter()
    for pp in data["pps"]:
        by[owner(pp)] += pp.get(key, 0)
    total = sum(by.values())
    print(f"\n## {title}: {total / 2**20:.1f} MiB\n")
    for site, b in by.most_common(n):
        if b < 64 * 1024:
            break
        print(f"{b / 2**20:8.2f} MiB  {site}")


table("gb", "at the heap's peak (t-gmax)")
table("eb", "at the end")
