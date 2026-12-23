#!/bin/sh
# Borderust setup for Linux. installer/build-linux-setup.sh appends the packed
# program to this script. Installs for the current user, without root:
#   sh Borderust_*_linux-x86_64-setup.run               install and start
#   sh Borderust_*_linux-x86_64-setup.run --no-start    install only
#   borderust-uninstall                                 remove
set -eu

VERSION="@VERSION@"
ID="io.github.niklas970.Borderust"
# The payload starts in this line.
PAYLOAD=@PAYLOAD@

bin="$HOME/.local/bin"
program="$bin/borderust"
remove="$bin/borderust-uninstall"

case "${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}" in
  de*) german=1 ;;
  *) german= ;;
esac

# say <German> <English>
say() {
  if [ -n "$german" ]; then echo "$1"; else echo "$2"; fi
}

# After a double click there is no terminal to read an error in.
fail() {
  message=$(say "$1" "$2")
  echo "$message" >&2
  if [ ! -t 2 ] && command -v kdialog >/dev/null; then
    kdialog --title Borderust --error "$message" || true
  fi
  exit 1
}

# Stops every Borderust of this user, also a bare program in another folder. It
# would keep the old version: a new start only shows its window.
# shellcheck disable=SC2016
stop='for process in /proc/[0-9]*; do
  exe=$(readlink "$process/exe" 2>/dev/null) || continue
  exe=${exe% (deleted)}
  case "${exe##*/}" in
    borderust|Borderust_*_linux-x86_64*) kill "${process#/proc/}" 2>/dev/null || true ;;
  esac
done'

start=1
case "${1:-}" in
  "") ;;
  --no-start) start= ;;
  *) fail "Unbekannte Option: $1" "Unknown option: $1" ;;
esac

[ "$(uname -s)-$(uname -m)" = "Linux-x86_64" ] ||
  fail "Borderust gibt es nur für Linux mit x86_64." "Borderust only exists for Linux on x86_64."

mkdir -p "$bin"
draft=$(mktemp "$bin/.borderust.XXXXXX")
trap 'rm -f "$draft"' EXIT
tail -n "+$PAYLOAD" "$0" | gzip -dc > "$draft" ||
  fail "Das Setup ist beschädigt. Bitte neu herunterladen." "The setup is damaged. Please download it again."
chmod 755 "$draft"
"$draft" --version >/dev/null ||
  fail "Borderust startet auf diesem System nicht." "Borderust does not run on this system."

cat > "$remove" <<END
#!/bin/sh
# Removes Borderust. Settings and pairings stay in ~/.config/borderust.
data="\${XDG_DATA_HOME:-\$HOME/.local/share}"
$stop
rm -f "$program" \\
  "\$data/applications/$ID.desktop" \\
  "\$data/icons/hicolor/scalable/apps/$ID.svg" \\
  "\${XDG_CONFIG_HOME:-\$HOME/.config}/autostart/$ID.desktop" \\
  "$remove"
END
chmod 755 "$remove"

eval "$stop"
# It frees its port for the new one.
sleep 1
mv -f "$draft" "$program"

say "Borderust $VERSION ist installiert: $program" "Borderust $VERSION is installed: $program"
say "Entfernen mit: $remove" "Remove it with: $remove"
if [ -n "$start" ]; then
  # Adds itself to the start menu.
  setsid "$program" >/dev/null 2>&1 </dev/null &
fi
exit 0
