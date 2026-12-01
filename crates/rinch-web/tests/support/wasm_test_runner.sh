#!/usr/bin/env bash
# The cargo runner for the wasm browser tests: `wasm-bindgen-test-runner`, and
# one thing more. A test that blocks the page's thread for good takes its whole
# program with it: the runner gives up at WASM_BINDGEN_TEST_TIMEOUT, and no
# other module of that program reports (a panic, or a test that waits for ever,
# ends that test alone: support/page_frame.js). So when the runner gives up on a
# program, each module of it is run on its own: the run still fails, every other
# module reports, and the log names the module that has no result.
#
# Use: CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=<this file, absolute>.
# WASM_BINDGEN_TEST_RUNNER names the real runner, if it is not on PATH.
set -uo pipefail
runner="${WASM_BINDGEN_TEST_RUNNER:-wasm-bindgen-test-runner}"
log="$(mktemp)"
trap 'rm -f "$log"' EXIT

# The runner kills its driver when it gives up, but not the browser, whose page
# then spins for ever. Its processes are the ones that inherited this variable.
# (On Linux, through /proc; elsewhere the browser is left.)
export RINCH_WASM_TEST_RUN="$$-$RANDOM-$RANDOM"
kill_browser() {
  local pid
  for pid in $(grep -lzxs "RINCH_WASM_TEST_RUN=$RINCH_WASM_TEST_RUN" /proc/[0-9]*/environ |
    cut -d/ -f3); do
    case "$(readlink "/proc/$pid/exe")" in
      *chrom* | *firefox* | *geckodriver*) kill -9 "$pid" 2>/dev/null ;;
    esac
  done
}

run() {
  "$runner" "$@" 2>&1 | tee "$log"
  local status="${PIPESTATUS[0]}"
  has_result || kill_browser
  return "$status"
}
has_result() {
  grep -q '^test result: ' "$log"
}

run "$@"
status=$?
# Passed, or failed and said which tests.
if [ "$status" -eq 0 ] || has_result; then
  exit "$status"
fi
wasm="$1"
shift
# A run already narrowed to some tests is not split further.
for arg in "$@"; do
  case "$arg" in
    --nocapture | --include-ignored | --ignored) ;;
    *) exit "$status" ;;
  esac
done
modules=$("$runner" "$wasm" --list 2>/dev/null |
  sed -n 's/^\([A-Za-z0-9_]*\)::.*: test$/\1/p' | sort -u)
if [ "$(wc -w <<<"$modules")" -lt 2 ]; then
  exit "$status"
fi
echo "The program ended with no result: running its modules one by one."
failed=()
unfinished=()
for module in $modules; do
  echo "--- module $module"
  if run "$wasm" "$@" "$module::"; then
    continue
  elif has_result; then
    failed+=("$module")
  else
    unfinished+=("$module")
    # A browser that does not start would be waited for once per module.
    if [ "${#unfinished[@]}" -ge 3 ]; then
      echo "Three modules ended with no result: giving up on the rest."
      break
    fi
  fi
done
echo "modules that failed: ${failed[*]:-none}"
echo "modules that did not finish: ${unfinished[*]:-none}"
exit "$status"
