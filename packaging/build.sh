#!/bin/sh
# Writes the files for the AUR and for winget from a published release:
#   packaging/build.sh <version> <folder>
# The folder gets aur/ and winget/, ready to send in. Needs curl and jq.
set -eu
version=$1
out=$2
here=$(dirname "$0")
repository=Niklas970/Borderust
id=io.github.niklas970.Borderust

fetch() {
  curl --silent --show-error --fail --location --retry 3 ${GH_TOKEN:+-H "Authorization: Bearer $GH_TOKEN"} "$1"
}

release=$(fetch "https://api.github.com/repos/$repository/releases/tags/v$version")

# GitHub counts the checksums itself.
asset() {
  sum=$(printf "%s" "$release" | jq -er --arg name "$1" '.assets[] | select(.name == $name) | .digest')
  echo "${sum#sha256:}"
}

# sum_of <path at the tag>
sum_of() {
  file=$(mktemp)
  curl --silent --show-error --fail --retry 3 -o "$file" \
    "https://raw.githubusercontent.com/$repository/v$version/$1"
  sha256sum "$file" | cut -d ' ' -f 1
  rm -f "$file"
}

program=$(asset "Borderust_${version}_linux-x86_64")
setup=$(asset "Borderust_${version}_x64-setup.exe")
logo=$(sum_of assets/logo.svg)
license=$(sum_of LICENSE)
desktop=$(sha256sum "$here/aur/$id.desktop" | cut -d ' ' -f 1)
date=$(printf "%s" "$release" | jq -er '.published_at[:10]')

rm -rf "$out/aur" "$out/winget"
mkdir -p "$out"
cp -r "$here/aur" "$here/winget" "$out"
sed -i \
  -e "s/@VERSION@/$version/g" \
  -e "s/@DATE@/$date/" \
  -e "s/@PROGRAM@/$program/" \
  -e "s/@SETUP@/$(echo "$setup" | tr '[:lower:]' '[:upper:]')/" \
  -e "s/@LOGO@/$logo/" \
  -e "s/@LICENSE@/$license/" \
  -e "s/@DESKTOP@/$desktop/" \
  "$out/aur/PKGBUILD" "$out"/winget/*.yaml
! grep -rn '@[A-Z]*@' "$out/aur" "$out/winget"
