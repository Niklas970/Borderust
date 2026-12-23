#!/bin/sh
# Builds the Linux setup:
#   installer/build-linux-setup.sh <version> <program> <output>
set -eu
script="$(dirname "$0")/linux-setup.sh"
payload=$(($(wc -l < "$script") + 1))
{
  sed -e "s/@VERSION@/$1/" -e "s/@PAYLOAD@/$payload/" "$script"
  gzip -9 -n -c "$2"
} > "$3"
chmod 755 "$3"
