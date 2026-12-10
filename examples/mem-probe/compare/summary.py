#!/usr/bin/env python3
"""The comparison table from measure.py's samples (run-compare.sh's OUT).

    summary.py OUT [--files N]

For each configuration and each point (start, filled, end) it prints the
median over the runs and the runs' range, in MiB:

- PSS+swap: Pss + SwapPss, the process's fair share of what it holds,
  resident or swapped out; the fair comparison on a machine that swaps;
- PSS, and its anonymous and file parts;
- private dirty (+ swap): Private_Dirty + Swap, what is the process's alone;
- RSS anon, RSS file, RSS shmem, swap (/proc/PID/status);
- VRAM, GTT: DRM fdinfo, drm-resident-*.

Then one more table: each configuration's lifetime peak RSS and its thread
count at start and at the end. The peak is the highest VmHWM measure.py read,
or, for rinch's mem-probe, the highest `hwm_kb` it printed itself: mem-probe
resets VmHWM after each of its own samples (`clear_refs`), so the VmHWM read
from outside covers only the last period, and the lifetime peak is the
highest of its per-period marks.

mem-probe goes on after its last `series` line (its own `end` detail, then
`malloc_trim`), so measure.py's stop races with the trim. The table warns
for each run whose end sample is nearer the probe's `trimmed` RssAnon than
its `end` one, where the trim freed more than 256 kB: that run's end was
read after the trim.

--files N adds the N biggest mappings (Pss + Swap) of each configuration
at the end point of its first run.
"""

import glob
import json
import os
import re
import statistics
import sys

POINTS = ("start", "filled", "end")


def metrics(s):
    st, ro = s["status"], s["rollup"]
    return {
        "PSS+swap": ro.get("Pss", 0) + ro.get("SwapPss", 0),
        "PSS": ro.get("Pss", 0),
        "PSS anon": ro.get("Pss_Anon", 0),
        "PSS file": ro.get("Pss_File", 0),
        "private dirty+swap": ro.get("Private_Dirty", 0) + ro.get("Swap", 0),
        "RSS anon": st.get("RssAnon", 0),
        "RSS file": st.get("RssFile", 0),
        "RSS shmem": st.get("RssShmem", 0),
        "swap": st.get("VmSwap", 0),
        # None where the app opened no DRM device (`measure.py`).
        "VRAM": s.get("vram_kb"),
        "GTT": s.get("gtt_kb"),
    }


def app_peak_kb(path):
    """The highest `hwm_kb` the app printed on its stdout (mem-probe only)."""
    peak = 0
    try:
        with open(path + ".stdout") as f:
            for line in f:
                m = re.search(r'"hwm_kb":(\d+)', line)
                if m:
                    peak = max(peak, int(m.group(1)))
    except OSError:
        pass
    return peak


def probe_end_anon(path):
    """mem-probe's own RssAnon at its `end` and `trimmed` details, or None."""
    found = {}
    try:
        with open(path + ".stdout") as f:
            for line in f:
                m = re.search(r'"point":"(end|trimmed)".*?"rss_anon_kb":(\d+)', line)
                if m and '"step":"detail"' in line:
                    found[m.group(1)] = int(m.group(2))
    except OSError:
        pass
    return found if len(found) == 2 else None


def load(out):
    runs = {}
    for path in sorted(glob.glob(os.path.join(out, "*.jsonl"))):
        m = re.match(r"(.+)-(\d+)\.jsonl$", os.path.basename(path))
        if not m:
            continue
        name, run = m.group(1), int(m.group(2))
        points = {"peak_kb": app_peak_kb(path), "probe_end": probe_end_anon(path)}
        with open(path) as f:
            for line in f:
                s = json.loads(line)
                hwm = s.get("status", {}).get("VmHWM", 0)
                points["peak_kb"] = max(points["peak_kb"], hwm)
                if s.get("point") in POINTS:
                    points[s["point"]] = s
        runs.setdefault(name, {})[run] = points
    return runs


def cell(values, scale=1024, digits=1):
    if not values:
        return "–"
    med = statistics.median(values) / scale
    lo, hi = min(values) / scale, max(values) / scale
    if len(values) == 1 or round(hi, digits) == round(lo, digits):
        return f"{med:.{digits}f}"
    return f"{med:.{digits}f} ({lo:.{digits}f}–{hi:.{digits}f})"


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    out = sys.argv[1]
    files = int(sys.argv[sys.argv.index("--files") + 1]) if "--files" in sys.argv else 0
    runs = load(out)
    names = list(runs)
    cols = list(metrics({"status": {}, "rollup": {}}))
    for point in POINTS:
        print(f"\n#### {point} (MiB, median of the runs, their range in brackets)\n")
        print("| app | runs | " + " | ".join(cols) + " |")
        print("|---|---|" + "---|" * len(cols))
        for name in names:
            samples = [r[point] for r in runs[name].values() if point in r]
            vals = [metrics(s) for s in samples]
            row = [cell([v[c] for v in vals if v[c] is not None]) for c in cols]
            print(f"| {name} | {len(samples)} | " + " | ".join(row) + " |")
    for name in names:
        for run, r in sorted(runs[name].items()):
            pe = r["probe_end"]
            if pe and "end" in r:
                ours = r["end"]["status"].get("RssAnon", 0)
                freed = pe["end"] - pe["trimmed"]
                # RssAnon moves by a few pages between reads: only a trim
                # that freed more than that can be told apart.
                if freed > 256 and abs(ours - pe["trimmed"]) < abs(ours - pe["end"]):
                    print(f"\nWARNING: {name} run {run}: end read after malloc_trim "
                          f"(RssAnon {ours} kB; probe end {pe['end']}, trimmed {pe['trimmed']})")
    print("\n#### Lifetime peak RSS (MiB) and threads (median of the runs, range in brackets)\n")
    print("| app | peak RSS | threads at start | threads at end |")
    print("|---|---|---|---|")
    for name in names:
        rs = runs[name].values()
        peak = cell([r["peak_kb"] for r in rs if r["peak_kb"]])
        thr = [cell([r[p]["status"].get("Threads", 0) for r in rs if p in r], 1, 0)
               for p in ("start", "end")]
        print(f"| {name} | {peak} | {thr[0]} | {thr[1]} |")
    if files:
        print(f"\n#### Biggest mappings at the end (first run; MiB of Pss + Swap)\n")
        for name in names:
            first = runs[name][min(runs[name])]
            if "end" not in first:
                continue
            top = first["end"]["smaps"]["top"][:files]
            parts = ", ".join(f"{os.path.basename(t['name'])} {(t['Pss'] + t['Swap']) / 1024:.1f}" for t in top)
            classes = first["end"]["smaps"]["classes"]
            cls = ", ".join(f"{k} {(v['Pss'] + v['Swap']) / 1024:.1f}" for k, v in sorted(classes.items()))
            print(f"- **{name}** ({cls}): {parts}")


if __name__ == "__main__":
    main()
