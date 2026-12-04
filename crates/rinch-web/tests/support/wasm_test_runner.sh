#!/usr/bin/env bash
# The cargo runner for the wasm browser tests: `wasm-bindgen-test-runner`, and
# one thing more. A test that blocks the page's thread for good takes its whole
# program with it: the runner gives up at WASM_BINDGEN_TEST_TIMEOUT, and no
# other module of that program reports (a panic, or a test that waits for ever,
# ends that test alone: support/page_frame.js). So when the runner gives up on a
# program, each module of it is run on its own, with the tests the first run
# chose in it: the run still fails, every other module reports, and the log
# names the module that has no result.
#
# Use: CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=<this file, absolute>, in CI
# and locally. WASM_BINDGEN_TEST_RUNNER names the real runner, if it is not on
# PATH. WASM_BINDGEN_TEST_TIMEOUT, the runner's budget for a whole program in
# seconds, is 900 when unset: the runner's own default (20) is less than a
# merged program takes, and less than page_frame.js's 60 for one test, and
# rinch-web's `it` took 261 s in Firefox on a desktop (2026-12-03). CI's job
# sets 180 for the other crates and 900 on the `it` lines.
set -uo pipefail
runner="${WASM_BINDGEN_TEST_RUNNER:-wasm-bindgen-test-runner}"
export WASM_BINDGEN_TEST_TIMEOUT="${WASM_BINDGEN_TEST_TIMEOUT:-900}"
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
# The names of the tests that these arguments select, one a line, sorted.
list() {
  "$runner" "$wasm" "$@" --list 2>/dev/null | sed -n 's/^\(.*\): test$/\1/p' | sort
}

run "$@"
status=$?
# Passed, or failed and said which tests.
if [ "$status" -eq 0 ] || has_result; then
  exit "$status"
fi
wasm="$1"
shift
original=("$@")

# The arguments that do not choose tests, kept for each module's run. The ones
# that do (a filter, --skip, --exact) are replaced by each module's selection.
kept=()
while [ "$#" -gt 0 ]; do
  case "$1" in
    --nocapture | --include-ignored | --ignored | --format=*) kept+=("$1") ;;
    --format) kept+=("$1" "${2-}") && shift ;;
    --skip) shift ;;
    --skip=* | --exact) ;;
    -*)
      echo "The program ended with no result, and its modules are not run one by one:"
      echo "wasm_test_runner.sh does not know the argument $1."
      exit "$status"
      ;;
    *) ;; # the filter
  esac
  shift
done

# The tests the first run chose, and every test the program has.
selected=$(list "${original[@]}")
all=$(list)

# The modules directly under $1 (a module path, or empty for the program's
# root) that hold some of the chosen tests, one a line, full paths.
children() {
  local prefix="${1:+$1::}"
  grep -F -- "$prefix" <<<"$selected" | grep "^$prefix[^:]*::" |
    sed "s/^\($prefix[^:]*\)::.*/\1/" | sort -u
}
# Whether module $1 (empty: the root) has chosen tests of its own, beside
# its submodules'.
has_own_tests() {
  grep -q "^${1:+$1::}[^:]*\$" <<<"$selected"
}

failed=()
unfinished=()
# Runs module $1's chosen tests alone. If that run too ends with no result,
# and every one of its tests is in a submodule (an area of the program, such
# as `focus`), each submodule is run alone in turn, and so on down: the
# module named last is the one that blocked.
run_module() {
  local module="$1" want name
  local args=("${kept[@]}" "$module::")
  echo "--- module $module"
  # The runner's filter is a substring, so `$module::` also picks a module
  # whose name ends with this one's, or a submodule of that name elsewhere.
  # Each test it picks that is not this module's chosen one is skipped by
  # its full name.
  want=$(grep "^$module::" <<<"$selected")
  while read -r name; do
    [ -n "$name" ] && args+=(--skip "$name")
  done < <(grep -F -- "$module::" <<<"$all" | grep -vxF -- "$want")
  if [ "$(list "${args[@]}")" != "$want" ]; then
    echo "Cannot choose module $module's tests alone: not run."
    unfinished+=("$module")
    return
  fi
  if run "$wasm" "${args[@]}"; then
    return
  elif has_result; then
    failed+=("$module")
  elif ! has_own_tests "$module" && [ "$(children "$module" | wc -l)" -ge 2 ]; then
    echo "Module $module ended with no result: running its modules one by one."
    split "$module"
  else
    unfinished+=("$module")
  fi
}
# Runs each module directly under $1 alone.
split() {
  local module
  for module in $(children "$1"); do
    # A browser that does not start would be waited for once per module.
    if [ "${#unfinished[@]}" -ge 3 ]; then
      echo "Three modules ended with no result: giving up on the rest."
      return
    fi
    run_module "$module"
  done
}

if has_own_tests "" || [ "$(children "" | wc -l)" -lt 2 ]; then
  echo "The program ended with no result, and not all its tests are in modules: nothing to split."
  exit "$status"
fi
echo "The program ended with no result: running its modules one by one."
split ""
echo "modules that failed: ${failed[*]:-none}"
echo "modules that did not finish: ${unfinished[*]:-none}"
exit "$status"
