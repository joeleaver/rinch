#!/usr/bin/env python3
"""Reports the amdgpu buffer objects live at each mark of a bo_trace log.

    python3 -I bo-report.py LOG BINARY [--frames N]

LOG is what bo_trace.so wrote (`BO_TRACE`), BINARY the program it traced
(its frames are resolved with addr2line; other objects' frames are printed
as object+offset). For each mark (and the end of the log) it prints the
live buffer objects by domain (VRAM, GTT), grouped by the first frames in
BINARY under the driver: which wgpu call (and which caller of it) made them.
"""
import collections
import subprocess
import sys

DOMAINS = {1: "CPU", 2: "GTT", 4: "VRAM", 8: "GDS", 16: "GWS", 32: "OA", 64: "DOORBELL"}


def domain_name(d):
    names = [n for bit, n in DOMAINS.items() if d & bit]
    return "|".join(names) or str(d)


def main():
    args = sys.argv[1:]
    frames = 3
    if "--frames" in args:
        i = args.index("--frames")
        frames = int(args[i + 1])
        del args[i : i + 2]
    log, binary = args
    exe = binary.rsplit("/", 1)[-1]
    live = {}
    snapshots = []
    for line in open(log):
        parts = line.split()
        if not parts:
            continue
        if parts[0] == "C":
            fd, handle, size, dom = parts[1], parts[2], int(parts[3]), int(parts[4])
            live[(fd, handle)] = (size, dom, parts[6:])
        elif parts[0] == "F":
            live.pop((parts[1], parts[2]), None)
        elif parts[0] == "#" and parts[1] == "mark":
            snapshots.append((parts[2], dict(live)))
    snapshots.append(("log-end", dict(live)))

    offsets = sorted(
        {f.split("+", 1)[1] for _, snap in snapshots for _, _, st in snap.values() for f in st if f.startswith(exe + "+")}
    )
    names = {}
    if offsets:
        out = subprocess.run(
            ["addr2line", "-f", "-C", "-e", binary] + offsets, capture_output=True, text=True
        ).stdout.splitlines()
        for i, off in enumerate(offsets):
            fn = out[2 * i] if 2 * i < len(out) else "?"
            names[off] = short(fn)

    def site(stack):
        ours = [names.get(f.split("+", 1)[1], f) for f in stack if f.startswith(exe + "+")]
        ours = [f for f in ours if not boring(f)]
        if not ours:
            return "driver only: " + " < ".join(stack[:3])
        return " < ".join(ours[:frames])

    for name, snap in snapshots:
        print(f"== {name}: {len(snap)} buffer objects")
        for dom in sorted({d for _, d, _ in snap.values()}):
            groups = collections.defaultdict(lambda: [0, 0])
            for size, d, stack in snap.values():
                if d == dom:
                    g = groups[site(stack)]
                    g[0] += 1
                    g[1] += size
            total = sum(g[1] for g in groups.values())
            print(f"  {domain_name(dom)}: {total / 1024:.0f} KiB")
            for s, (n, b) in sorted(groups.items(), key=lambda kv: -kv[1][1]):
                print(f"    {b / 1024:9.0f} KiB  {n:4d}  {s}")


def short(fn):
    # Drop generic arguments and hashes so one call site reads as one line.
    out, depth = [], 0
    for c in fn:
        if c == "<":
            depth += 1
        elif c == ">":
            depth -= 1
        elif depth == 0:
            out.append(c)
    s = "".join(out)
    if "::h" in s:
        s = s[: s.rfind("::h")]
    return s


def boring(fn):
    return any(
        fn.startswith(p)
        for p in ("wgpu_hal::", "ash::", "gpu_allocator::", "core::", "alloc::", "std::", "parking_lot")
    )


if __name__ == "__main__":
    main()
