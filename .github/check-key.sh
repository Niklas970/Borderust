#!/bin/sh
# Programs only accept updates signed with the key built into them. Fails if
# this signature comes from another one:
#   .github/check-key.sh <file.sig>
set -eu
# Both start with two bytes for the method, then eight for the key.
number() { base64 -d | od -An -tx1 -j2 -N8; }
key=$(sed -n 's/^const PUBLIC_KEY: &str = "\(.*\)";$/\1/p' crates/core/src/update.rs | number)
signed=$(base64 -d < "$1" | sed -n 2p | tr -d '\r' | number)
if [ -z "$key" ] || [ "$key" != "$signed" ]; then
  echo "The secret TAURI_SIGNING_PRIVATE_KEY does not belong to PUBLIC_KEY in update.rs"
  exit 1
fi
