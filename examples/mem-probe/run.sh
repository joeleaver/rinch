#!/bin/bash
# Runs every mem-probe scene on both renderers in an isolated headless KWin
# (4K output, so the resize scene can reach 3840x2160) and writes one JSONL
# per run to OUT (default: target/mem-probe), then the summary table.
#
#   examples/mem-probe/run.sh [OUT] [SCENE...]
#
# The GPU runs use the discrete GPU unless RINCH_GPU_PREFERENCE says otherwise.
# rinch's default (#3364) is the GPU Mesa's device-select layer lists first,
# which under the headless KWin can be an iGPU (it is on the RX 9070 XT +
# Ryzen machine the recorded numbers in docs/internals/memory-gpu.md come
# from).
set -eu
export RINCH_GPU_PREFERENCE=${RINCH_GPU_PREFERENCE:-high-performance}
root=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:-$root/target/mem-probe}
shift || true
scenes=${*:-text markup images editor zoo resize gallery notes}
bin=$root/target/release/mem-probe
mkdir -p "$out"
for scene in $scenes; do
    for renderer in software gpu; do
        echo "mem-probe: $scene on $renderer" >&2
        RINCH_RENDERER=$renderer "$root/scripts/isolated-session.sh" --kwin --width 3840 --height 2160 -- \
            "$bin" --scene "$scene" >"$out/$scene-$renderer.jsonl" 2>"$out/$scene-$renderer.log" ||
            echo "mem-probe: $scene on $renderer exited $?" >&2
    done
done
python3 -I "$root/examples/mem-probe/summary.py" "$out"/*.jsonl
