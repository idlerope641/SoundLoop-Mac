#!/bin/sh
# Build a Mac release and publish it.
#
#   ./ship.sh 1.0.6
#
# macOS runners on this account never leave the queue, so the GitHub workflow
# cannot be relied on. This does the same job here and is the way to ship.
set -eu

version="${1:-}"
[ -n "$version" ] || { echo "usage: $0 <version>, e.g. $0 1.0.6" >&2; exit 2; }
tag="mac-v$version"

cd "$(dirname "$0")"

cargo build --release --manifest-path app/Cargo.toml

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/soundloop-mac"
cp app/target/release/Soundloop "$work/soundloop-mac/Soundloop"
# The setup program installs the app and takes the helpers with it; it needs
# Soundloop beside it, which is why both go in one folder.
cp app/target/release/SoundloopSetup "$work/soundloop-mac/SoundloopSetup"
# Ad-hoc signing (free): every arm64 binary should be signed, and it avoids the
# "damaged and can't be opened" flavour of the Gatekeeper error.
codesign --force --sign - "$work/soundloop-mac/Soundloop" "$work/soundloop-mac/SoundloopSetup"

# The launcher goes in the zip too, so a download has the same obvious way in.
printf '#!/bin/sh\n# Starts Soundloop without the Gatekeeper warning.\nexec "$(dirname "$0")/Soundloop" "$@"\n' \
  > "$work/soundloop-mac/Open Soundloop.command"
chmod +x "$work/soundloop-mac/Open Soundloop.command"

# A .app too, so the download is findable in Spotlight and can be dragged to
# Applications, rather than being three loose files.
app="$work/soundloop-mac/Soundloop Mac.app"
mkdir -p "$app/Contents/MacOS"
cat > "$app/Contents/MacOS/Soundloop Mac" <<'WRAP'
#!/bin/sh
here="$(cd "$(dirname "$0")/../../.." 2>/dev/null && pwd)"
if [ -x "$HOME/Applications/Soundloop/Soundloop" ]; then
  exec "$HOME/Applications/Soundloop/Soundloop" "$@"
fi
exec "$here/Soundloop" "$@"
WRAP
chmod +x "$app/Contents/MacOS/Soundloop Mac"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Soundloop Mac</string>
  <key>CFBundleDisplayName</key><string>Soundloop Mac</string>
  <key>CFBundleExecutable</key><string>Soundloop Mac</string>
  <key>CFBundleIdentifier</key><string>com.idlerope.soundloop.mac</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
codesign --force --sign - "$app" >/dev/null 2>&1 || true

asset="$work/Soundloop-$version-mac-arm64.zip"
( cd "$work" && zip -qry "$asset" soundloop-mac )

if git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
  echo "tag $tag already exists, keeping it"
else
  git tag "$tag"
  git push origin "$tag"
fi

if gh release view "$tag" -R idlerope641/SoundLoop-Mac >/dev/null 2>&1; then
  gh release upload "$tag" "$asset" -R idlerope641/SoundLoop-Mac --clobber
else
  gh release create "$tag" "$asset" -R idlerope641/SoundLoop-Mac \
    --title "Soundloop $version (Mac)" \
    --notes "Mac build for Apple silicon."
fi

# gh can leave a release as a draft, which /releases/latest skips and the app
# then reads as "no published releases yet".
gh release edit "$tag" -R idlerope641/SoundLoop-Mac --draft=false >/dev/null

echo "published $tag"
