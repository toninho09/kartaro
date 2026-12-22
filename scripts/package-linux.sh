#!/usr/bin/env bash
# Makes the Linux packages in OUT from a release binary (T-15): the archive, the AppImage and the
# PKGBUILD for the AUR.
# Usage: scripts/package-linux.sh <binary> <out> [build-info]
# Needs: mksquashfs (squashfs-tools), curl, sha256sum.
set -euo pipefail

binary=$(realpath "$1")
mkdir -p "$2"
out=$(realpath "$2")
info=${3:+$(realpath "$3")}
cd "$(dirname "$0")/.."

target=x86_64-unknown-linux-gnu
# The program at the start of the AppImage. It mounts the rest of the file.
runtime_url=https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
runtime_sha=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d

version=$("$binary" --version | awk '{print $2}')
package=kartaro-$version-$target
appimage=kartaro-$version-x86_64.AppImage
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The archive.
mkdir "$work/$package"
cp README.md LICENSE-MIT LICENSE-APACHE packaging/linux/kartaro.desktop packaging/linux/kartaro.png \
  ${info:+"$info"} "$work/$package/"
install -m755 "$binary" "$work/$package/kartaro"
tar -czf "$out/$package.tar.gz" --owner=0 --group=0 -C "$work" "$package"

# The AppImage. It has the binary, not the system libraries.
app=$work/AppDir
install -Dm755 "$binary" "$app/usr/bin/kartaro"
install -Dm644 packaging/linux/kartaro.desktop "$app/usr/share/applications/kartaro.desktop"
install -Dm644 packaging/linux/kartaro.png "$app/usr/share/icons/hicolor/512x512/apps/kartaro.png"
install -Dm644 -t "$app/usr/share/licenses/kartaro" LICENSE-MIT LICENSE-APACHE
ln -s usr/bin/kartaro "$app/AppRun"
ln -s usr/share/applications/kartaro.desktop "$app/kartaro.desktop"
ln -s usr/share/icons/hicolor/512x512/apps/kartaro.png "$app/kartaro.png"
ln -s kartaro.png "$app/.DirIcon"
curl -fsSL --retry 3 -o "$work/runtime" "$runtime_url"
echo "$runtime_sha  $work/runtime" | sha256sum --check --quiet
mksquashfs "$app" "$work/root.squashfs" -root-owned -noappend -comp zstd -quiet -no-progress
cat "$work/runtime" "$work/root.squashfs" >"$out/$appimage"
chmod 755 "$out/$appimage"

cd "$out"
sha256sum "$package.tar.gz" >"$package.tar.gz.sha256"
sha256sum "$appimage" >"$appimage.sha256"
sed -e "s/@VERSION@/$version/" -e "s/@SHA256@/$(cut -d' ' -f1 "$package.tar.gz.sha256")/" \
  "$OLDPWD/packaging/aur/PKGBUILD" >PKGBUILD
echo "package-linux: ok ($package.tar.gz, $appimage, PKGBUILD)"
