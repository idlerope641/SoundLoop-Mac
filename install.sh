#!/bin/sh
# Install Soundloop for Apple silicon.
#
#   curl -fsSL https://raw.githubusercontent.com/idlerope641/SoundLoop-Mac/main/install.sh | sh
#
# Fetching this way leaves no quarantine flag on the files, so macOS opens them
# without the "unidentified developer" wall a browser download brings.
set -eu

dest="$HOME/Applications/Soundloop"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

echo "Looking up the newest release…"
url="$(curl -fsSL https://api.github.com/repos/idlerope641/SoundLoop-Mac/releases/latest \
  | grep -o '"browser_download_url": *"[^"]*mac-arm64\.zip"' \
  | head -1 | cut -d'"' -f4)"
[ -n "$url" ] || { echo "No release found." >&2; exit 1; }

echo "Downloading ${url##*/}"
curl -fsSL -o "$tmp/app.zip" "$url"
unzip -q "$tmp/app.zip" -d "$tmp/unpacked"

rm -rf "$dest"
mkdir -p "$dest"
# A flat copy: the layout inside the zip may change, this does not.
find "$tmp/unpacked" -type f -perm -u+x -maxdepth 3 \
  \( -name Soundloop -o -name SoundloopSetup \) -exec cp {} "$dest/" \;
xattr -dr com.apple.quarantine "$dest" 2>/dev/null || true
codesign --force --sign - "$dest/Soundloop" "$dest/SoundloopSetup" 2>/dev/null || true
chmod +x "$dest/Soundloop" "$dest/SoundloopSetup"

echo
echo "Installed to $dest"
echo "Run \"$dest/SoundloopSetup\" to finish setting up, or open $dest/Soundloop to start it."

if command -v open >/dev/null 2>&1; then
  open "$dest" >/dev/null 2>&1 || true
fi
