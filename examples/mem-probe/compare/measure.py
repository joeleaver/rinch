#!/usr/bin/env python3
"""Measures one monitor app from outside, from /proc: the same method for
rinch's mem-probe and the GTK and Qt copies (README.md).

    measure.py OUT.jsonl -- COMMAND [ARG...]

Runs COMMAND (inside an isolated session: run-compare.sh starts it in one)
and reads its stdout for the scene's `series` lines, which rinch's mem-probe
and the copies print alike (`"step":"series","points":N`). At points 0
(start: the window settled, the history empty), 300 (filled: the history
just full) and 900 (end: it has scrolled twice its length, 15 minutes at
the real pace) it stops the process (SIGSTOP), so nothing changes while it
reads, and writes a full sample:

- /proc/PID/status: VmRSS, RssAnon, RssFile, RssShmem, VmSwap, VmHWM;
- /proc/PID/smaps_rollup: Pss and its anon/file/shmem parts, Private_Dirty,
  Swap and SwapPss;
- /proc/PID/smaps by mapping: Rss, Pss, Private_Dirty and Swap of each file
  and of the anonymous kinds, totalled by class (file, anon, shmem, gpu);
- DRM fdinfo: each DRM client's drm-total-* and drm-resident-* keys (VRAM,
  GTT), each client once.

Every 60 points between them it writes a light sample (status, rollup, DRM)
without stopping the process. After the end sample it ends the process
(mem-probe exits by itself; the copies wait to be ended).

One JSON line per sample to OUT; the app's own stdout goes to OUT.stdout
and its stderr to OUT.stderr.
"""

import json
import os
import re
import signal
import subprocess
import sys
import time

FULL = {0: "start", 300: "filled", 900: "end"}
LIGHT_EVERY = 60
END = 900

STATUS_KEYS = ("VmRSS", "RssAnon", "RssFile", "RssShmem", "VmSwap", "VmHWM", "Threads")
SERIES = re.compile(rb'"step":"series"[^\n]*?"points":(\d+)')


def kib(value):
    """'12 kB' / '2 MiB' / '0' -> KiB."""
    parts = value.split()
    if not parts:
        return 0
    n = int(parts[0])
    unit = parts[1] if len(parts) > 1 else ""
    return {"": n // 1024, "B": n // 1024, "kB": n, "KiB": n, "MiB": n * 1024, "GiB": n * 1024 * 1024}.get(unit, n)


def status(pid):
    out = {}
    with open(f"/proc/{pid}/status") as f:
        for line in f:
            key, _, value = line.partition(":")
            if key in STATUS_KEYS:
                out[key] = int(value.split()[0])
    return out


def rollup(pid):
    out = {}
    with open(f"/proc/{pid}/smaps_rollup") as f:
        for line in f:
            key, _, value = line.partition(":")
            if value.strip().endswith("kB"):
                out[key] = int(value.split()[0])
    return out


def mapping_class(name):
    if name.startswith("/dev/dri/"):
        return "gpu"
    if name.startswith("/memfd:") or name.startswith("/dev/shm/") or name.startswith("/SYSV") or "(deleted)" in name:
        return "shmem"
    if name.startswith("/"):
        return "file"
    return "anon"


def smaps(pid, top=25):
    """Rss/Pss/Private_Dirty/Swap by mapping name, and totals by class."""
    by_name = {}
    name = None
    fields = ("Rss", "Pss", "Private_Dirty", "Swap")
    with open(f"/proc/{pid}/smaps") as f:
        for line in f:
            head = line.split(None, 5)
            if len(head) >= 5 and "-" in head[0] and ":" not in head[0]:
                name = head[5].strip() if len(head) > 5 else "[anon]"
                by_name.setdefault(name, dict.fromkeys(fields, 0))
                continue
            key, _, value = line.partition(":")
            if key in fields and name is not None:
                by_name[name][key] += int(value.split()[0])
    classes = {}
    for n, v in by_name.items():
        c = classes.setdefault(mapping_class(n), dict.fromkeys(fields, 0))
        for k in fields:
            c[k] += v[k]
    ranked = sorted(by_name.items(), key=lambda kv: kv[1]["Pss"] + kv[1]["Swap"], reverse=True)
    return {"classes": classes, "top": [dict(name=n, **v) for n, v in ranked[:top]]}


def drm(pid):
    """Every DRM client the process holds, once each: its size keys in KiB."""
    clients = {}
    fdinfo = f"/proc/{pid}/fdinfo"
    try:
        fds = os.listdir(fdinfo)
    except OSError:
        return []
    for fd in fds:
        try:
            with open(f"{fdinfo}/{fd}") as f:
                text = f.read()
        except OSError:
            continue
        if "drm-client-id" not in text:
            continue
        client = {}
        for line in text.splitlines():
            key, _, value = line.partition(":")
            value = value.strip()
            if key in ("drm-client-id", "drm-pdev", "drm-driver"):
                client[key] = value
            elif is_memory_key(key):
                client[key] = kib(value)
        clients[(client.get("drm-pdev"), client.get("drm-client-id"))] = client
    return list(clients.values())


def is_memory_key(key):
    """Whether an fdinfo key is memory (as `gpu_mem.rs` reads them): the DRM
    usage stats' memory keys, not `drm-total-cycles-*` (xe, i915), whose
    unitless value would read as bytes."""
    if key.startswith("drm-total-cycles-"):
        return False
    return key.startswith(("drm-total-", "drm-resident-", "drm-memory-", "drm-shared-"))


def drm_sum(clients, key):
    """The sum of `key` over the clients, or None where none reports it."""
    values = [c[key] for c in clients if key in c]
    return sum(values) if values else None


def first_known(*values):
    return next((v for v in values if v is not None), None)


def sample(pid, points, full, t0):
    s = {"points": points, "t": round(time.monotonic() - t0, 2)}
    if points in FULL:
        s["point"] = FULL[points]
    s["status"] = status(pid)
    s["rollup"] = rollup(pid)
    clients = drm(pid)
    s["vram_kb"] = first_known(drm_sum(clients, "drm-resident-vram"), drm_sum(clients, "drm-memory-vram"))
    s["gtt_kb"] = first_known(drm_sum(clients, "drm-resident-gtt"), drm_sum(clients, "drm-memory-gtt"))
    if full:
        s["drm"] = clients
        s["smaps"] = smaps(pid)
    return s


def main():
    if len(sys.argv) < 4 or sys.argv[2] != "--":
        sys.exit(__doc__)
    out_path = sys.argv[1]
    cmd = sys.argv[3:]
    t0 = time.monotonic()
    with open(out_path + ".stderr", "wb") as err, open(out_path + ".stdout", "wb") as app_out, open(
        out_path, "w"
    ) as out:
        proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=err)
        pid = proc.pid
        meta = {"cmd": cmd, "pid": pid, "env": {k: v for k, v in os.environ.items() if k.startswith(("GSK_", "GDK_", "QT_", "QSG_", "RINCH_"))}}
        out.write(json.dumps({"meta": meta}) + "\n")
        out.flush()
        done = False
        for line in proc.stdout:
            app_out.write(line)
            m = SERIES.search(line)
            if not m or done:
                continue
            points = int(m.group(1))
            full = points in FULL
            if not full and points % LIGHT_EVERY:
                continue
            try:
                if full:
                    os.kill(pid, signal.SIGSTOP)
                try:
                    s = sample(pid, points, full, t0)
                finally:
                    if full:
                        os.kill(pid, signal.SIGCONT)
            except (OSError, ProcessLookupError) as e:
                print(f"measure: sample at {points} failed: {e}", file=sys.stderr)
                continue
            out.write(json.dumps(s) + "\n")
            out.flush()
            if points >= END:
                done = True
                # mem-probe exits by itself after its own end lines; the copies wait.
                try:
                    proc.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    proc.terminate()
        try:
            status_code = proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()
            status_code = proc.wait()
        if not done:
            print(f"measure: {cmd[0]} ended (status {status_code}) before point {END}", file=sys.stderr)
            sys.exit(1)


if __name__ == "__main__":
    main()
