"""Summarises mem-probe JSONL runs: one row a run, in MiB.

settled: after the first frames. peak heap / peak RSS: the highest
high-water mark of any step. end: after the last step. glibc free: free
memory glibc kept at the end. trim: RSS malloc_trim gave back.
"""
import json
import sys


def mib(kb):
    return f"{kb / 1024:.1f}"


print("| run | settled heap | settled RSS | peak heap | peak RSS | end heap | end RSS | glibc free | trim | GPU mapped |")
print("|---|---|---|---|---|---|---|---|---|---|")
for path in sys.argv[1:]:
    rows = [json.loads(l) for l in open(path) if l.startswith("{")]
    steps = [r for r in rows if r["step"] != "trim"]
    trim = [r for r in rows if r["step"] == "trim"]
    if not steps:
        print(f"| {path} | (no samples) |")
        continue
    first, last = steps[0], steps[-1]
    name = path.rsplit("/", 1)[-1].removesuffix(".jsonl")
    print(
        "| " + " | ".join([
            name,
            mib(first["heap_kb"]),
            mib(first["rss_kb"]),
            mib(max(r["heap_peak_kb"] for r in steps[1:] or steps)),
            mib(max(r["hwm_kb"] for r in steps[1:] or steps)),
            mib(last["heap_kb"]),
            mib(last["rss_kb"]),
            mib(last["malloc_free_kb"]),
            mib(trim[0]["rss_freed_by_trim_kb"]) if trim else "-",
            mib(max(r["gpu_mapped_kb"] for r in steps)),
        ]) + " |"
    )
