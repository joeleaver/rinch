#!/bin/bash
# Measures rinch's mem-probe monitor scene and its GTK 4 and Qt 6 copies
# with one method (measure.py, from /proc), each in its own headless KWin
# (scripts/isolated-session.sh --kwin --width 1920 --height 1080), then
# prints the table (summary.py).
#
#   examples/mem-probe/compare/run-compare.sh [--period MS] [--runs N] [--out DIR] [CONFIG...]
#
# A run of every configuration goes at once (one KWin each), and the runs
# one after another: at the real pace (--period 1000, the default) a run
# is 15 minutes, so three take about 50. --period 20 is the fast mode, for
# checking the setup. CONFIGs default to all of them (`--list` names them).
# Needs target/release/mem-probe (cargo build --release -p mem-probe) and
# the copies (make, README.md).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
period=1000
runs=3
out=
while [ $# -gt 0 ]; do
    case $1 in
        --period) period=$2; shift 2 ;;
        --runs) runs=$2; shift 2 ;;
        --out) out=$2; shift 2 ;;
        --list) list=1; shift ;;
        *) break ;;
    esac
done
out=${out:-$root/target/mem-compare/$(date +%Y-%m-%d)-p$period}
probe=$root/target/release/mem-probe
b=$here/build

# name|environment|command
configs=(
    "rinch-gpu|RINCH_RENDERER=gpu|$probe --scene monitor --period $period"
    "rinch-software|RINCH_RENDERER=software|$probe --scene monitor --period $period"
    "gtk-vulkan|GSK_RENDERER=vulkan|$b/gtk4-monitor --period $period"
    "gtk-vulkan-gskpath|GSK_RENDERER=vulkan|$b/gtk4-monitor --snapshot --period $period"
    "gtk-ngl|GSK_RENDERER=ngl|$b/gtk4-monitor --period $period"
    "gtk-cairo|GSK_RENDERER=cairo|$b/gtk4-monitor --period $period"
    "qt-widgets||$b/qt-widgets-monitor --period $period"
    "qt-quick-opengl||$b/qt-quick-monitor --period $period"
    "qt-quick-vulkan|QSG_RHI_BACKEND=vulkan|$b/qt-quick-monitor --period $period"
    "qt-quick-software|QT_QUICK_BACKEND=software|$b/qt-quick-monitor --period $period"
)
if [ -n "${list:-}" ]; then
    for c in "${configs[@]}"; do echo "${c%%|*}"; done
    exit 0
fi
wanted=" $* "
mkdir -p "$out"
for run in $(seq 1 "$runs"); do
    pids=()
    for c in "${configs[@]}"; do
        IFS='|' read -r name envs cmd <<<"$c"
        if [ "$wanted" != "  " ] && [[ $wanted != *" $name "* ]]; then continue; fi
        echo "run-compare: run $run of $runs, $name" >&2
        # shellcheck disable=SC2086 # envs and cmd are word lists
        env $envs "$root/scripts/isolated-session.sh" --kwin --width 1920 --height 1080 -- \
            python3 -I "$here/measure.py" "$out/$name-$run.jsonl" -- $cmd \
            >"$out/$name-$run.session.log" 2>&1 &
        pids+=($!)
    done
    status=0
    for p in "${pids[@]}"; do wait "$p" || status=1; done
    [ $status = 0 ] || echo "run-compare: a session of run $run failed (see $out/*.session.log)" >&2
done
python3 -I "$here/summary.py" "$out"
