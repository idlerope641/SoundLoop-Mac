# Soundloop for macOS (Apple silicon)

This is the same program as the Windows original, made to build and run on a
Mac with an Apple (ARM64) processor. The window, its screens and its features
are unchanged; only the parts that talked to Windows were given Mac versions.

**Nothing here was compiled on a Mac.** On a PC only the *compiling* of the Mac
target could be checked (it compiles with no errors and no warnings). The
linking and the running have to be done on the Mac itself.

## What changed, and why

Every change below fills the same gap: the original reached for something
Windows-only. Each one now has both a Windows form and a Mac form, so the
project still builds on Windows as well.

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
| Clicked a playlist path | Backslashes kept | Backslashes turned into slashes |

Playlist entries are the one place the two systems meet: a `.m3u` written on a
PC holds `C:\Music\one.mp3`, and one written on a Mac holds `/Users/me/one.mp3`.
Both are understood on both systems, so a playlist can be carried across.

The clipboard went through `egui`'s own Windows-only helper before; it now uses
`arboard`, which works on both systems.

## Building

Install Rust from rustup.rs, then in this folder:

    cargo build --release

The program appears in `target/release/Soundloop`. It must be started from a
folder that also holds `ffmpeg`, `yt-dlp` and `deno` (see below), because
converting and downloading use them.

## Before it will build: the C toolchain

The Mac link step needs a real C compiler and a macOS SDK. Install Apple's
command line tools once:

    xcode-select --install

and accept the licence. Check it with `cc --version`; if that prints nothing,
the link will fail with `linker cc not found`.

## The helper programs

Copy the three macOS builds in beside the program:

- `ffmpeg` — converting. Get it from evermeet.cx or `brew install ffmpeg`.
- `yt-dlp` — downloading. The macOS binary from its releases page.
- `deno` — the JavaScript engine the YouTube step runs on. The `aarch64-apple-darwin` build.

Make them runnable: `chmod +x ffmpeg yt-dlp deno`. Without them the window
still opens and playlists still import; only converting and downloading stop.

macOS will refuse to run unsigned downloads the first time. Either
right-click, Open, then Open again, or clear the mark with
`xattr -d com.apple.quarantine ffmpeg` (same for the others).

## Checking the window draws

    ./Soundloop --screenshot shot.png

That draws about 120 frames, saves the picture and exits without taking focus
from whatever else is open.

## Notes

- An update is only offered to an installed copy, which means one at
  `~/Applications/Soundloop/Soundloop`. Running it straight from the build
  folder will not check for updates.
- The updater expects a release asset named `Soundloop-v<version>-mac-arm64.zip`
  and unpacks it over the install folder. The Windows name is still
  `Soundloop-<version>.exe`, so both can sit in the same release.
- The tests run with `cargo test`. The 9 `live_` tests reach the network and
  are off unless you set `SOUNDLOOM_NET=1`.
