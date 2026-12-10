#!/usr/bin/env python3
"""Runs N apps at once in one session and samples each one's memory, to see
what they share (docs/design/shared-library.md).

    multi.py OUT.json WAIT_S -- COMMAND [ARG...] [-- COMMAND [ARG...] ...]

Starts every COMMAND at once (run it inside one isolated session:
`scripts/isolated-session.sh --kwin -- multi.py ...`, so the apps share a
compositor and a page cache, as a desktop's do), waits WAIT_S seconds for
them to settle, stops them all (SIGSTOP, so nothing moves while it reads),
then reads from /proc for each:

- smaps_rollup: Pss and its file/anon/shmem parts, Rss, Private_Dirty;
- smaps by mapping: Rss, Pss, Private_Dirty and Swap of each file, so the
  executable, `librinch_dylib.so`, `libstd-*.so` and the system's libraries
  can be told apart.

and writes one JSON object: {"apps": [{"cmd", "pid", "rollup", "files"}]}.
It then ends them (SIGTERM, SIGKILL after 3 s). An app that exited before
the sample is an error: its numbers would be missing from the total.
"""

import json
import os
import signal
import subprocess
import sys
import time


def rollup(pid):
    out = {}
    with open(f"/proc/{pid}/smaps_rollup") as f:
        for line in f:
            key, _, value = line.partition(":")
            if value.strip().endswith("kB"):
                out[key] = int(value.split()[0])
    return out


def files(pid):
    """Rss/Pss/Private_Dirty (KiB) of each mapped file, summed over its mappings."""
    out = {}
    name = None
    with open(f"/proc/{pid}/smaps") as f:
        for line in f:
            head = line.split()
            if not head:
                continue
            if "-" in head[0] and not head[0].endswith(":"):
                # A mapping's header: address perms offset dev inode [path].
                name = head[5] if len(head) > 5 and head[5].startswith("/") else None
                continue
            if name is None:
                continue
            key = head[0].rstrip(":")
            if key in ("Rss", "Pss", "Private_Dirty", "Swap"):
                entry = out.setdefault(name, {"Rss": 0, "Pss": 0, "Private_Dirty": 0, "Swap": 0})
                entry[key] += int(head[1])
    return out


def main():
    out_path, wait_s = sys.argv[1], float(sys.argv[2])
    rest = sys.argv[3:]
    if not rest or rest[0] != "--":
        sys.exit("usage: multi.py OUT.json WAIT_S -- COMMAND ... [-- COMMAND ...]")
    commands, current = [], []
    for arg in rest[1:]:
        if arg == "--":
            commands.append(current)
            current = []
        else:
            current.append(arg)
    commands.append(current)
    procs = []
    for i, cmd in enumerate(commands):
        log = open(f"{out_path}.{i}.log", "wb")
        procs.append((cmd, subprocess.Popen(cmd, stdout=log, stderr=subprocess.STDOUT)))
    time.sleep(wait_s)
    dead = [cmd for cmd, p in procs if p.poll() is not None]
    if dead:
        for _, p in procs:
            p.kill()
        sys.exit(f"multi.py: exited before the sample: {dead}")
    for _, p in procs:
        os.kill(p.pid, signal.SIGSTOP)
    apps = []
    for cmd, p in procs:
        apps.append({"cmd": cmd, "pid": p.pid, "rollup": rollup(p.pid), "files": files(p.pid)})
    for _, p in procs:
        os.kill(p.pid, signal.SIGCONT)
        p.terminate()
    deadline = time.time() + 3
    for _, p in procs:
        try:
            p.wait(max(0.1, deadline - time.time()))
        except subprocess.TimeoutExpired:
            p.kill()
            p.wait()
    with open(out_path, "w") as f:
        json.dump({"apps": apps}, f)


if __name__ == "__main__":
    main()
