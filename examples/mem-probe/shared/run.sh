#!/bin/bash
# Measures N rinch apps running at once, linked three ways
# (docs/design/shared-library.md):
#
#   examples/mem-probe/shared/run.sh OUTDIR STATIC_DIR DYLIB_DIR [RUNS]
#
# STATIC_DIR is a release target dir built the usual way, DYLIB_DIR one built
# with `--features mem-probe/shared-rinch,hello-rinch-dom/shared-rinch` (both
# with `-p mem-probe -p hello-rinch-dom`). For each renderer (software, gpu),
# N in 1 3 6 and each layout below, RUNS times (default 3), it starts N apps
# in one headless KWin (multi.py) and samples them all once settled:
#
# - static-copies: N different files, each a copy of the static mem-probe:
#   N statically linked apps, which share no page of their own code;
# - static-same:   N processes of one static file: a multi-call binary;
# - dylib:         N different files, each a copy of the dylib-linked
#                  mem-probe, all loading one librinch_dylib.so and libstd;
# - static-mix / dylib-mix: monitor and hello-rinch-dom alternating, each
#   app its own file: two different apps, static or on the one library.
#
# Every app copy is a new file (cp), so it shares no page cache with another.
set -eu
out=$1 static=$2 dylib=$3 runs=${4:-3}
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
# The pinned toolchain (rust-toolchain.toml), the one the dylib was built with.
sysroot_lib=$(cd "$root" && echo "$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n "s/^host: //p")/lib")
bins=$out/bin
mkdir -p "$out" "$bins"
# The suite's shared libraries side by side, found through the apps' $ORIGIN
# run path (their build.rs): librinch_dylib.so and the toolchain's libstd it
# was linked against.
cp "$dylib"/release/librinch_dylib.so "$sysroot_lib"/libstd-*.so "$bins/"

monitor=(--scene monitor --period 1000)

# app LAYOUT INDEX: the command line of the INDEX-th app of a layout.
app() {
    local layout=$1 i=$2 kind=monitor
    case $layout in
        *-mix) if [ $((i % 2)) = 1 ]; then kind=hello; fi ;;
    esac
    local src name
    case $layout in
        static-same) echo "$bins/static-mem-probe ${monitor[*]}"; return ;;
        static-*) src=$static ;;
        dylib*) src=$dylib ;;
    esac
    if [ $kind = hello ]; then name=hello-rinch-dom; else name=mem-probe; fi
    local copy=$bins/$layout-$name-$i
    [ -e "$copy" ] || cp "$src/release/$name" "$copy"
    if [ $kind = hello ]; then echo "$copy"; else echo "$copy ${monitor[*]}"; fi
}

cp "$static/release/mem-probe" "$bins/static-mem-probe"
for run in $(seq 1 "$runs"); do
    for renderer in software gpu; do
        for n in 1 3 6; do
            for layout in static-copies static-same dylib static-mix dylib-mix; do
                if [ $n = 1 ] && [[ $layout == *-mix || $layout == static-same ]]; then continue; fi
                args=()
                for i in $(seq 0 $((n - 1))); do
                    # shellcheck disable=SC2207 # the app's words
                    args+=(-- $(app "$layout" "$i"))
                done
                name=$renderer-$layout-n$n-r$run
                echo "run.sh: $name" >&2
                RINCH_RENDERER=$renderer \
                    MESA_SHADER_CACHE_DIR=$HOME/.cache/mem-probe-mesa \
                    "$root/scripts/isolated-session.sh" --kwin --width 1920 --height 1080 -- \
                    python3 -I "$here/multi.py" "$out/$name.json" 12 "${args[@]}" \
                    >"$out/$name.session.log" 2>&1 || echo "run.sh: $name failed" >&2
            done
        done
    done
done
python3 -I "$here/summary.py" "$out"
