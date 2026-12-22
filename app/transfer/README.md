# Soundloop for macOS (Apple silicon)

This is the same program as the Windows original, made to build and run on a
Mac with an Apple (ARM64) processor. The window, its screens and its features
are unchanged; only the parts that talked to Windows were given Mac versions.

**It has now been built and run on a Mac.** Built here with `cargo build
--release` on macOS 27 (arm64), zero errors and zero warnings, both binaries,
and all 101 unit tests pass natively. `--screenshot` writes a real 2180×1480
PNG. There is no Tauri in this project: it is a Rust program drawn with
`eframe`/`egui`, so it makes a plain executable rather than a `.app`/`.dmg`
(copy it into one with the instructions at the end).

## What changed, and why

Every change below fills the same gap: the original reached for something
Windows-only. Each now has both a Windows form and a Mac form, so the project
still builds on Windows as well.

| What the original did | Windows (unchanged) | On the Mac |
|---|---|---|
| Listed the drives it can send songs to | Drive letters from Win32 | The volumes under `/Volumes`, plus the startup disk |
| Read a volume's label | `GetVolumeInformationW` | The volume's folder name |
| Reported free space | `GetDiskFreeSpaceExW` | `statfs` |
| Ejected a drive | A shell "Eject" verb | `diskutil eject` |
| Kept settings | `%APPDATA%\Soundloom` | `~/Library/Application Support/Soundloop` |
| Found the person's folder | `%USERPROFILE%` | `$HOME` |
| Opened a folder for you | `explorer.exe` | `open` |
| Made a window flash-free | `CREATE_NO_WINDOW` | Nothing to do |
| Installed and updated itself | A `.cmd` script run by `cmd` | An `sh` script |
| Uninstalled itself | `taskkill`, `reg`, `rmdir` | `pkill`, `rm -rf` |
| Listed itself in the app list | Registry entry | Nothing (a Mac app is dragged to the bin) |
| Checked a download's version | Product-version resource | None; the version comes from the name |
| Named the helper programs | `ffmpeg.exe` etc. | `ffmpeg` etc. |
| Read a Spotify account export | PowerShell `ConvertFrom-Json` | `serde_json`, on every system |
| Found the helper programs | Beside the program only | Beside the program, then the PATH |

There is no separate sound driver to replace: playback and conversion both go
through the `ffmpeg` helper, which is the same program on both systems and
talks to CoreAudio itself. The clipboard went through `egui`'s own Windows-only
helper before and now uses `arboard`, which works on both.

Playlist entries are the one place the two systems meet: a `.m3u` written on a
PC holds `C:\Music\one.mp3`, and one written on a Mac holds `/Users/me/one.mp3`.
Both are understood on both systems, so a playlist can be carried across.

## Building

Install Rust from rustup.rs, then in this folder:

    xcode-select --install    # once; the link step needs a C compiler and SDK
    cargo build --release

The program appears in `target/release/Soundloop`.

## The helper programs

Copy the three macOS builds in beside the program, or put them anywhere on your
PATH (`/usr/local/bin`, or `/opt/homebrew/bin` with Homebrew):

- `ffmpeg` — converting, and how audio reaches CoreAudio.
- `yt-dlp` — downloading.
- `deno` — the JavaScript engine the YouTube step runs on.

Then `chmod +x ffmpeg yt-dlp deno`. Without them the window still opens and
playlists still import; only converting and downloading stop.

macOS refuses unsigned downloads the first time. Right-click, Open, then Open
again, or clear the mark with `xattr -d com.apple.quarantine ffmpeg`.

## Checking the window draws

    ./Soundloop --screenshot shot.png

That draws about 120 frames, saves the picture and exits without taking focus
from whatever else is open.

## Making a real .app you can double-click

    cargo build --release
    mkdir -p Soundloop.app/Contents/MacOS Soundloop.app/Contents/Resources
    cp target/release/Soundloop Soundloop.app/Contents/MacOS/
    cp logo.png Soundloop.app/Contents/Resources/
    cp ffmpeg yt-dlp deno Soundloop.app/Contents/MacOS/

`Soundloop.app/Contents/Info.plist`:

    <?xml version="1.0" encoding="UTF-8"?>
    <!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN"
      "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
    <plist version="1.0"><dict>
      <key>CFBundleName</key><string>Soundloop</string>
      <key>CFBundleIdentifier</key><string>com.soundloop.app</string>
      <key>CFBundleExecutable</key><string>Soundloop</string>
      <key>CFBundleIconFile</key><string>logo</string>
      <key>CFBundlePackageType</key><string>APPL</string>
      <key>CFBundleShortVersionString</key><string>1.0.4</string>
      <key>NSHighResolutionCapable</key><true/>
    </dict></plist>

An unsigned `.app` runs from anywhere on the same Mac. `codesign -s - -f
Soundloop.app` gives it an ad-hoc signature, which is enough locally but not for
handing to someone else.

A `.dmg` is just a disk image around that folder:

    hdiutil create -volname Soundloop -srcfolder Soundloop.app -ov -format UDZO Soundloop.dmg

## Notes

- An update is only offered to an installed copy, which means one at
  `~/Applications/Soundloop/Soundloop`. Running it straight from the build
  folder will not check for updates.
- The updater expects a release asset named `Soundloop-v<version>-mac-arm64.zip`
  and unpacks it over the install folder. The Windows name is still
  `Soundloop-<version>.exe`, so both can sit in the same release.
- The tests run with `cargo test`. The 9 `live_` tests reach the network and
  are off unless you set `SOUNDLOOM_NET=1`.
- Still Windows-shaped, on purpose: `SoundloopSetup` calls itself "this PC" and
  its release publishing writes `.exe` asset names.
