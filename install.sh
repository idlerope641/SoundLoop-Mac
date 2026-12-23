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
for f in Soundloop SoundloopSetup ffmpeg yt-dlp deno; do
  src="$(find "$tmp/unpacked" -maxdepth 3 -type f -name "$f" | head -1)"
  [ -n "$src" ] && cp "$src" "$dest/"
done
xattr -dr com.apple.quarantine "$dest" 2>/dev/null || true
for f in Soundloop SoundloopSetup ffmpeg yt-dlp deno; do
  [ -f "$dest/$f" ] && codesign --force --sign - "$dest/$f" 2>/dev/null
  [ -f "$dest/$f" ] && chmod +x "$dest/$f"
done
chmod +x "$dest/Soundloop" "$dest/SoundloopSetup"

# A launcher run through Terminal: Gatekeeper assesses programs started from
# Finder, but not a program a shell starts, so this opens without the warning.
printf '#!/bin/sh\n# Starts Soundloop without the Gatekeeper warning.\nexec "$(dirname "$0")/Soundloop" "$@"\n' \
  > "$dest/Open Soundloop.command"
chmod +x "$dest/Open Soundloop.command"
# A real .app, otherwise Spotlight and Launchpad never see the program. The
# bundle from the download is used as it is, icon and all.
version="$(printf '%s' "$url" | sed 's#.*/Soundloop-\(.*\)-mac-arm64\.zip#\1#')"
rm -rf "$HOME/Applications/Soundloop Mac.app"
if [ -d "$tmp/unpacked/soundloop-mac/Soundloop Mac.app" ]; then
  cp -R "$tmp/unpacked/soundloop-mac/Soundloop Mac.app" "$dest/../Soundloop Mac.app"
else
  app="$HOME/Applications/Soundloop Mac.app"
  mkdir -p "$app/Contents/MacOS"
  printf '#!/bin/sh\nexec "%s/Soundloop" "$@"\n' "$dest" > "$app/Contents/MacOS/Soundloop Mac"
  chmod +x "$app/Contents/MacOS/Soundloop Mac"
  printf '<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleName</key><string>Soundloop Mac</string><key>CFBundleExecutable</key><string>Soundloop Mac</string><key>CFBundleIdentifier</key><string>com.idlerope.soundloop.mac</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>' \
    > "$app/Contents/Info.plist"
fi
codesign --force --sign - "$HOME/Applications/Soundloop Mac.app" >/dev/null 2>&1 || true
touch "$HOME/Applications/Soundloop Mac.app"
# Record what went in, so an update can tell what is installed.
printf '%s\n' "$version" > "$dest/version.txt"

echo
echo "Installed to $dest"
echo "Open \"Soundloop Mac\" from Applications, or double-click \"Open Soundloop\" in the folder."
echo "SoundloopSetup installs the helper programs and needs a right-click > Open on first run."

if command -v open >/dev/null 2>&1; then
  open "$dest" >/dev/null 2>&1 || true
fi
