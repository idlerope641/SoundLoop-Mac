# Soundloop for Mac

Mac release feed for Soundloop on Apple-silicon Macs.

**Windows feed: [idlerope641/SoundLoop](https://github.com/idlerope641/SoundLoop)**

Releases of the Mac build live here. The Mac build's Settings point at this
repository, so an installed copy reads the newest `mac-v*` release from it.

Releases are tagged `mac-v<version>` and the build is attached to each release as
`Soundloop-<version>-mac-arm64.zip`. Ship one with `./ship.sh <version>`. The tag prefix keeps Mac releases out of the
Windows feed's "latest", and the Windows app never sees these releases.

## Source

`app/` holds the Rust + egui source. Build with:

```sh
cd app
cargo build --release
```

Requires Apple's command line tools.

To install from a release: `curl -fsSL https://raw.githubusercontent.com/idlerope641/SoundLoop-Mac/main/install.sh | sh`

The builds are ad-hoc signed, not notarized (that needs a paid Apple account), so
macOS shows "couldn't be opened, could contain malware" when a copy is started
from Finder. Either:

- double-click **`Open Soundloop`** — a shell-started program is not assessed,
  so there is no warning, or
- right-click `Soundloop` once and choose Open.

`SoundloopSetup` needs the same one-time right-click.

Every release carries the three helper programs (`ffmpeg`, `yt-dlp`, `deno`), so a
download converts straight away. They are not committed to the repository.
