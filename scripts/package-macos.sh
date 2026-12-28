#!/usr/bin/env bash
# Makes the macOS packages in OUT from a release binary (T-28): the archive, the app bundle in a
# zip file and the cask file for the Homebrew tap.
# Usage: scripts/package-macos.sh <binary> <out> [build-info]
# Needs: sips, iconutil, ditto, plutil, shasum (in macOS).
set -euo pipefail

binary=$(realpath "$1")
mkdir -p "$2"
out=$(realpath "$2")
info=${3:+$(realpath "$3")}
cd "$(dirname "$0")/.."

target=aarch64-apple-darwin
app_name=Kartaro

version=$("$binary" --version | awk '{print $2}')
package=kartaro-$version-$target
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The archive, for a manual install.
mkdir "$work/$package"
cp README.md LICENSE-MIT LICENSE-APACHE ${info:+"$info"} "$work/$package/"
install -m755 "$binary" "$work/$package/kartaro"
tar -czf "$out/$package.tar.gz" -C "$work" "$package"

# The app bundle. macOS reads the name, the icon and the identifier from Info.plist.
# https://developer.apple.com/documentation/bundleresources/information-property-list
app=$work/$app_name.app
contents=$app/Contents
mkdir -p "$contents/MacOS" "$contents/Resources"
install -m755 "$binary" "$contents/MacOS/kartaro"
sed "s/@VERSION@/$version/" packaging/macos/Info.plist >"$contents/Info.plist"
plutil -lint "$contents/Info.plist" >/dev/null
printf APPL >"$contents/PkgInfo"
cp LICENSE-MIT LICENSE-APACHE "$contents/Resources/"

# The icon, from the PNG of Linux. iconutil makes the .icns from the sizes that macOS asks.
iconset=$work/kartaro.iconset
mkdir "$iconset"
for size in 16 32 128 256 512; do
  sips -z $size $size packaging/linux/kartaro.png --out "$iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  if ((double <= 512)); then
    sips -z $double $double packaging/linux/kartaro.png --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
  fi
done
iconutil -c icns "$iconset" -o "$contents/Resources/kartaro.icns"
ditto -c -k --sequesterRsrc --keepParent "$app" "$out/$package.zip"

cd "$out"
shasum -a 256 "$package.tar.gz" >"$package.tar.gz.sha256"
shasum -a 256 "$package.zip" >"$package.zip.sha256"
sed -e "s/@VERSION@/$version/" -e "s/@SHA256@/$(cut -d' ' -f1 "$package.zip.sha256")/" \
  "$OLDPWD/packaging/homebrew/kartaro.rb" >kartaro.rb
echo "package-macos: ok ($package.tar.gz, $package.zip, kartaro.rb)"
