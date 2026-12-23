# Soundloop Mac — rules for build agents

This working copy is the **Mac** build. It is one of two repositories:

| Repository | Platform | Where |
| --- | --- | --- |
| `idlerope641/SoundLoop-Mac` | Mac (this one) | `origin` of this checkout |
| `idlerope641/SoundLoop` | Windows | separate checkout, never push there from here |

## Git

- Push `main` here when your work builds and its tests pass. Nothing else.
- **Never push this checkout at `SoundLoop`.** The hooks enforce it — they live in `githooks/`
  and are installed with `git config core.hooksPath githooks` (worth running after a fresh clone).
  If the hook aborts, the remote or the tag is wrong, not the hook.
- Release with `./ship.sh <version>` — it builds, tags `mac-v<version>` and publishes the
  zip. The tag prefix keeps Mac releases out of the Windows feed's "latest"; a plain
  `v1.2.3` tag breaks that. `.github/workflows/mac-release.yml` does the same on `mac-v*`
  tags, but macOS runners on this account sit in the queue indefinitely, so don't count on it.
- Tag only when the build is clean: `cargo build` and `cargo test` both pass.
- `DEFAULT_REPO` in `src/update.rs` must keep pointing at `SoundLoop-Mac`. Its test
  pins it; changing it silently repoints where installed copies update from.
- Never commit `app/target/`, the helper binaries (`ffmpeg`, `yt-dlp`, `deno`), or the
  patch scratch files — `.gitignore` covers them.

## Build

- Source is `app/`; that is where files change.
- Requires Apple's command line tools (`xcode-select --install`).
- Helper programs are not committed; the app fetches them at runtime.
