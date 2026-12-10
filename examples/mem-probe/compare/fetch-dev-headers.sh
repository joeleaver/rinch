#!/bin/bash
# Puts the GTK4 and Qt6 development files (headers, pkg-config files, the
# unversioned .so links) in a user-space prefix, for a machine that has the
# libraries themselves (GTK 4 and Qt 6 runtime packages, as any GNOME or KDE
# desktop does) but not their -dev packages, and no root to install them.
#
#   examples/mem-probe/compare/fetch-dev-headers.sh [PREFIX]
#
# PREFIX defaults to ~/.local/opt/mem-probe-compare-dev. It downloads the
# Debian/Ubuntu -dev packages of the versions apt would install (`apt
# download`, no root), unpacks them under PREFIX, points their .pc files at
# PREFIX and their .so links at the system's libraries. The apps then link
# the system's own GTK and Qt, as a distribution's app would: their build
# only needs `PKG_CONFIG_PATH=PREFIX/usr/lib/x86_64-linux-gnu/pkgconfig`
# (the Makefile sets it from DEVROOT).
#
# With root, `apt install libgtk-4-dev qt6-base-dev qt6-declarative-dev`
# does the same and the Makefile needs no DEVROOT.
set -eu
dest=${1:-$HOME/.local/opt/mem-probe-compare-dev}
arch=$(dpkg-architecture -qDEB_HOST_MULTIARCH 2>/dev/null || echo x86_64-linux-gnu)
pkgs=(libgtk-4-dev libgraphene-1.0-dev qt6-base-dev qt6-declarative-dev)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$dest"
( cd "$work" && apt download "${pkgs[@]}" )
for deb in "$work"/*.deb; do
    dpkg-deb -x "$deb" "$dest"
done
# The .pc files say prefix=/usr: make it PREFIX/usr for these packages only.
for pc in "$dest"/usr/lib/"$arch"/pkgconfig/*.pc "$dest"/usr/share/pkgconfig/*.pc; do
    [ -e "$pc" ] || continue
    sed -i "s|^prefix=/usr\$|prefix=$dest/usr|" "$pc"
done
# The -dev packages' libfoo.so -> libfoo.so.N links are relative: point them
# at the system's libraries.
for link in "$dest"/usr/lib/"$arch"/*.so; do
    [ -L "$link" ] || continue
    target=$(readlink "$link")
    case $target in /*) continue ;; esac
    ln -sfn "/usr/lib/$arch/$target" "$link"
done
echo "fetch-dev-headers: development files in $dest"
echo "build with: make -C $(dirname "$0") DEVROOT=$dest"
