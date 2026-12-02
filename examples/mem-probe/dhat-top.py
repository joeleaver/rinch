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


def parse(frame):
    """(function, file) of a dhat frame string."""
    m = re.match(r"^(?:0x[0-9a-f]+: )?(.*?)(?: \((.*)\))?$", frame)
    return m.group(1), m.group(2) or ""


def owner(pp):
    """What was allocated (the innermost generic frame naming a type outside
    std), and where in rinch: the first frame in a rinch crate."""
    what, where = None, None
    for i in pp["fs"]:
        func, path = parse(frames[i])
        if what is None:
            t = re.search(r"<([a-z_]+::[A-Za-z_:]+)", func)
            if t and not re.match(r"(alloc|core|std)::", t.group(1)):
                what = t.group(1).split("<")[0]
        if "rinch" in path and "mem-probe" not in path:
            where = f"{func[:60]} ({path.split('/src/')[0].rsplit('/', 1)[-1]}/{path.split('/src/')[-1]})"
            break
    return f"{what or '?'} @ {where or '?'}"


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
