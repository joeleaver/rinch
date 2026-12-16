#!/usr/bin/env bash
# Remove the apt sources the runner image adds that no rinch job installs
# from, before `apt-get update` (#3753). Usage: drop-unused-sources.sh [APT_DIR]
# (default /etc/apt; the tests pass a fixture directory). Run as root in CI.
#
# Why. `apt-get update` fails, exit 100, if any one source fails, so every
# third-party source on the image puts that vendor's server in the path of
# every job, even though nothing rinch installs comes from it. Each step after
# a failed update is skipped, and the job is red without running any Rust:
#   - Google Chrome (dl.google.com): its CDN sometimes serves a `Packages.gz`
#     whose hash doesn't match the index it advertises. Three re-runs didn't
#     clear it. (The Chrome browser itself is preinstalled and stays.
#     Only its apt source goes.)
#   - Microsoft (packages.microsoft.com): it answers `InRelease` with
#     403 Forbidden ("no longer signed"), for example in `check-freebsd` on
#     Landing run 49753945618 and in `docs (rustdoc)` on PR #3689.
#
# A source is matched by the host it points to, not its file name, since the
# image has changed file names (`.list` to deb822 `.sources`). The script only
# deletes whole files under sources.list.d, and only those that list nothing
# but unused hosts. If a matched host is still listed after that (in the main
# sources.list, or in a file shared with a source that's needed), it fails
# rather than letting `apt-get update` fail later on a server nobody needs.
#
# Every other source, the Ubuntu archive among them, is left alone, and its
# failures stay fatal: there's no `|| true` here or in the action, and no retry.
set -euo pipefail

apt_dir=${1:-/etc/apt}
# Hosts of sources no rinch job uses. Add one here, with its reason above,
# rather than in a workflow.
unused='packages\.microsoft\.com|dl\.google\.com'

# The lines of file $2 that match $1. Nothing printed when there are none;
# a failure when grep fails (status 2, an unreadable file), not a silent pass.
matching() { grep -hE "$1" "$2" || [ $? -eq 1 ]; }
enabled="^[^#]*($unused)"
source_line='^[[:space:]]*(deb(-src)?[[:space:]]|URIs:)'

# The files apt reads sources from. It skips other names in sources.list.d
# (`*.save` backups and so on), and so does this script.
shopt -s nullglob
files=()
[ -e "$apt_dir/sources.list" ] && files+=("$apt_dir/sources.list")
files+=("$apt_dir"/sources.list.d/*.list "$apt_dir"/sources.list.d/*.sources)

for f in "${files[@]}"; do
  [ "$f" = "$apt_dir/sources.list" ] && continue  # never deleted
  mine=$(matching "$enabled" "$f")
  [ -n "$mine" ] || continue
  # A file that lists another host as well (a deb822 file with several
  # stanzas, say) is kept, so that source isn't lost along with it. The
  # check below then fails and names the line.
  # A deb822 `URIs:` line can name several, so take out the unused URIs
  # and see whether any other is left.
  others=$(matching "$source_line" "$f" \
    | sed -E "s#[a-z+]+://[^[:space:]]*($unused)[^[:space:]]*##g" \
    | { grep -E '://' || [ $? -eq 1 ]; })
  if [ -n "$others" ]; then
    echo "keeping $f: it also lists $others"
    continue
  fi
  echo "dropping unused apt source $f"
  rm -f -- "$f"
done

# Read the list again: what was dropped is gone.
files=()
[ -e "$apt_dir/sources.list" ] && files+=("$apt_dir/sources.list")
files+=("$apt_dir"/sources.list.d/*.list "$apt_dir"/sources.list.d/*.sources)
if [ ${#files[@]} -eq 0 ]; then
  echo "::error::no apt source is left in $apt_dir"
  exit 1
fi

# What's still enabled. A commented-out line doesn't count. grep exits 1 for
# no match. Any other status (2, an unreadable file) is an error, not a pass.
status=0
left=$(grep -HnE "$enabled" "${files[@]}") || status=$?
if [ "$status" -eq 0 ]; then
  echo "::error::an unused apt source is still configured; apt-get update would depend on it:"
  echo "$left"
  exit 1
elif [ "$status" -ne 1 ]; then
  exit "$status"
fi

# And what's left, for the log. None left means the image changed under us
# (the Ubuntu archive is always needed), so that's an error too.
kept=$(grep -hE "$source_line" "${files[@]}") || {
  echo "::error::no apt source is left in $apt_dir"
  exit 1
}
echo "apt sources in use:"
echo "$kept" | sort -u
