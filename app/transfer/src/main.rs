// Windows: no console window flashes up behind the program. The attribute is
// ignored by the other platforms' compilers.
#![windows_subsystem = "windows"]
use eframe::egui::*;
use std::{
    collections::BTreeSet,
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::*,
    time::Duration,
};

// Telling Windows to start a helper without a console. A command is made quiet
// with `cfg_quiet()` from the trait below: that sets the flag on Windows and
// does nothing everywhere else, so the call sites read the same on both.
#[cfg(windows)]
trait QuietCmd {
    fn cfg_quiet(&mut self) -> &mut Self;
}

#[cfg(windows)]
impl QuietCmd for Command {
    fn cfg_quiet(&mut self) -> &mut Self {
        use std::os::windows::process::CommandExt;
        self.creation_flags(0x0800_0000);
        self
    }
}

/// Reads a colour from the palette in use, e.g. `pal!(ink)`.
macro_rules! pal {
    ($role:ident) => {
        palette().$role
    };
}

/// Paints the whole widget set from the palette in use. Called at start and
/// whenever the light/dark switch is flipped.
fn apply_style(ctx: &Context) {
    let dark = palette().paper != LIGHT.paper;
    let mut v = if dark { Visuals::dark() } else { Visuals::light() };
    v.panel_fill = pal!(dim);
    v.window_fill = pal!(paper);
    v.extreme_bg_color = pal!(field);
    v.faint_bg_color = pal!(soft);
    v.selection.bg_fill = pal!(select);
    v.selection.stroke = Stroke::new(1_f32, pal!(accent));
    v.hyperlink_color = pal!(accent);
    v.widgets.inactive.bg_fill = pal!(soft);
    v.widgets.inactive.weak_bg_fill = pal!(soft);
    v.widgets.inactive.bg_stroke = Stroke::new(1_f32, pal!(border));
    v.widgets.hovered.bg_fill = pal!(select);
    v.widgets.hovered.weak_bg_fill = pal!(select);
    v.widgets.hovered.bg_stroke = Stroke::new(1_f32, pal!(border));
    v.widgets.active.bg_fill = pal!(select);
    v.widgets.active.weak_bg_fill = pal!(select);
    v.widgets.inactive.fg_stroke = Stroke::new(1_f32, pal!(ink));
    v.widgets.hovered.fg_stroke = Stroke::new(1_f32, pal!(ink));
    v.widgets.active.fg_stroke = Stroke::new(1_f32, pal!(ink));
    v.widgets.noninteractive.fg_stroke = Stroke::new(1_f32, pal!(ink));
    v.window_stroke = Stroke::new(1_f32, pal!(border));
    v.override_text_color = Some(pal!(ink));
    ctx.set_theme(if dark { Theme::Dark } else { Theme::Light });
    ctx.set_visuals(v);
}



static CODECS: [&str; 6] = [
    "libmp3lame",
    "flac",
    "pcm_s16le",
    "aac",
    "libvorbis",
    "pcm_s16be",
];
/// The colours of the window. Two versions, so the whole window can be
/// switched between a light and a dark look.
#[derive(Clone, Copy)]
struct Palette {
    /// Main text.
    ink: Color32,
    /// Faded text and small labels.
    gray: Color32,
    /// Folder rows, which stay warm in both looks.
    folder: Color32,
    /// Panel background behind everything.
    dim: Color32,
    /// Card and window background, in front of `dim`.
    paper: Color32,
    /// Editable field background.
    field: Color32,
    border: Color32,
    soft: Color32,
    select: Color32,
    /// Every other queue row, so the eye follows a line across.
    row: Color32,
    /// A queue row under the pointer.
    row_hover: Color32,
    /// The row being worked on right now.
    busy_bg: Color32,
    /// A list well that sits inside a card (song lists, settings lists).
    well: Color32,
    /// The one accent colour, for buttons and links.
    accent: Color32,
    /// On-accent text.
    on_accent: Color32,
    good: Color32,
    bad: Color32,
    /// Tinted blocks for notices and tool strips.
    warn_bg: Color32,
    warn_line: Color32,
    warn_ink: Color32,
    pale: Color32,
    good_bg: Color32,
    good_ink: Color32,
    bad_bg: Color32,
    bad_ink: Color32,
}

const LIGHT: Palette = Palette {
    ink: Color32::from_rgb(27, 32, 42),
    gray: Color32::from_rgb(101, 111, 128),
    folder: Color32::from_rgb(226, 154, 55),
    dim: Color32::from_rgb(243, 246, 250),
    paper: Color32::from_rgb(255, 255, 255),
    field: Color32::WHITE,
    border: Color32::from_rgb(214, 220, 229),
    soft: Color32::from_rgb(238, 242, 248),
    select: Color32::from_rgb(224, 235, 255),
    accent: Color32::from_rgb(43, 106, 220),
    on_accent: Color32::WHITE,
    good: Color32::from_rgb(24, 145, 105),
    row: Color32::from_rgb(250, 251, 254),
    row_hover: Color32::from_rgb(247, 249, 253),
    busy_bg: Color32::from_rgb(234, 242, 255),
    well: Color32::from_rgb(250, 251, 254),
    bad: Color32::from_rgb(199, 58, 74),
    warn_bg: Color32::from_rgb(253, 247, 236),
    warn_line: Color32::from_rgb(240, 222, 190),
    warn_ink: Color32::from_rgb(138, 96, 36),
    pale: Color32::from_rgb(240, 245, 253),
    good_bg: Color32::from_rgb(234, 247, 241),
    good_ink: Color32::from_rgb(29, 92, 74),
    bad_bg: Color32::from_rgb(253, 236, 239),
    bad_ink: Color32::from_rgb(122, 36, 51),
};

const DARK: Palette = Palette {
    ink: Color32::from_rgb(232, 236, 243),
    gray: Color32::from_rgb(154, 165, 182),
    folder: Color32::from_rgb(226, 168, 82),
    dim: Color32::from_rgb(23, 26, 32),
    paper: Color32::from_rgb(32, 36, 44),
    field: Color32::from_rgb(44, 49, 59),
    border: Color32::from_rgb(60, 67, 79),
    soft: Color32::from_rgb(43, 48, 57),
    select: Color32::from_rgb(41, 64, 105),
    accent: Color32::from_rgb(96, 152, 245),
    on_accent: Color32::from_rgb(12, 16, 22),
    good: Color32::from_rgb(78, 200, 158),
    row: Color32::from_rgb(38, 43, 52),
    row_hover: Color32::from_rgb(47, 53, 64),
    busy_bg: Color32::from_rgb(34, 49, 72),
    well: Color32::from_rgb(26, 29, 35),
    bad: Color32::from_rgb(233, 110, 124),
    warn_bg: Color32::from_rgb(50, 43, 30),
    warn_line: Color32::from_rgb(88, 74, 47),
    warn_ink: Color32::from_rgb(226, 186, 122),
    pale: Color32::from_rgb(38, 46, 61),
    good_bg: Color32::from_rgb(31, 48, 42),
    good_ink: Color32::from_rgb(140, 219, 187),
    bad_bg: Color32::from_rgb(51, 34, 39),
    bad_ink: Color32::from_rgb(240, 168, 176),
};

thread_local! {
    /// The palette in use. Drawing code asks for colours by their role, so it
    /// reads the same whatever the mode.
    static PAL: std::cell::Cell<Palette> = const { std::cell::Cell::new(LIGHT) };
}

fn set_palette(p: Palette) {
    PAL.with(|c| c.set(p));
}

fn palette() -> Palette {
    PAL.with(|c| c.get())
}

const FORM: [&str; 6] = ["MP3", "FLAC", "WAV", "M4A", "OGG", "AIFF"];
const AUDIO_EXTS: [&str; 29] = [
    "mp3", "flac", "wav", "m4a", "aac", "ogg", "oga", "opus", "wma", "aiff", "aif", "alac",
    "ape", "wv", "mp4", "m4b", "mka", "ac3", "amr", "au", "caf", "mpc", "ra", "ram", "ts",
    "m2ts", "m4r", "webm", "m4p",
];
const PLAYLIST_EXTS: [&str; 7] = ["m3u", "m3u8", "pls", "csv", "tsv", "txt", "json"];
mod device;
mod drm;
mod exports;
mod memory;
mod update;
mod web;

/// The helper programs are called `ffmpeg.exe` on Windows and plain `ffmpeg`
/// on a Mac, so the name is built from the running system rather than fixed.
const FFMPEG_NAME: &str = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };

/// Named in the title strip and the shelf heading, so a Mac copy says macOS.
const OS_NAME: &str = if cfg!(windows) { "Windows" } else { "macOS" };

/// Finds a program by name on the search path. A Mac normally has these
/// installed through Homebrew rather than copied next to the app, so a plain
/// name is tried when no bundled copy is found.
fn on_path(name: &str) -> Option<PathBuf> {
    let dirs = std::env::var_os("PATH")?;
    std::env::split_paths(&dirs)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

fn ffmpeg_path() -> PathBuf {
    let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(FFMPEG_NAME);
    if let Ok(exe) = std::env::current_exe() {
        if let Some(near) = exe.parent().map(|d| d.join(FFMPEG_NAME)) {
            if near.is_file() {
                path = near;
            }
        }
    }
    if path.is_file() {
        return path;
    }
    on_path(FFMPEG_NAME).unwrap_or(path)
}

fn engine() -> Command {
    let mut cmd = Command::new(ffmpeg_path());
    quiet_console(&mut cmd);
    cmd
}

/// Starts a helper program without a console window of its own.
///
/// Windows creates one for every console program; a Mac has no consoles for
/// these and needs nothing done. Keeping this in one place means the many call
/// sites read the same on both systems.
fn quiet_console(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        cmd.cfg_quiet();
    }
    cmd
}

/// Opens a folder in the system's file manager.
fn reveal(path: &Path) {
    let shown = path.display().to_string();
    let program = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut cmd = Command::new(program);
    cmd.arg(&shown);
    if cfg!(windows) {
        quiet_console(&mut cmd);
    }
    let _ = cmd.spawn();
}
/// The picture formats a cover can arrive in. WebP and AVIF are re-encoded to
/// JPEG, because older tag readers (Windows Media Player among them) only
/// understand JPEG and PNG.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ImageKind {
    Jpeg,
    Png,
    Webp,
    Other,
}

/// Song information written into every converted file.
pub struct Meta {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub track: String,
    pub year: String,
    pub genre: String,
    /// Cover-art image to embed.
    pub cover: Option<PathBuf>,
    pub cover_kind: Option<ImageKind>,
}

#[allow(dead_code)]
fn convert(
    src: PathBuf,
    dir: PathBuf,
    f: usize,
    q: &str,
    meta: Option<&Meta>,
) -> Result<PathBuf, String> {
    convert_progress(
        src.clone(),
        dir,
        f,
        q,
        meta,
        web::audio_seconds(&src),
        &|_| {},
    )
}

/// Reads one `out_time_us=` line from ffmpeg and turns it into a 0-1 fraction
/// of the song's length.
fn time_fraction(line: &str, secs: u64) -> Option<f32> {
    let stamp = line
        .strip_prefix("out_time_us=")
        .or_else(|| line.strip_prefix("out_time_ms="))?;
    let us = stamp.trim().parse::<f64>().ok()?;
    if secs == 0 {
        return None;
    }
    Some(((us / 1_000_000.0) / secs as f64).clamp(0.0, 1.0) as f32)
}

fn convert_progress(
    src: PathBuf,
    dir: PathBuf,
    f: usize,
    q: &str,
    meta: Option<&Meta>,
    secs: Option<u64>,
    pct: &dyn Fn(f32),
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("The output folder couldn't be created ({e})."))?;
    let stem = meta
        .map(|m| {
            if m.artist.trim().is_empty() {
                m.title.clone()
            } else {
                format!("{} - {}", m.artist, m.title)
            }
        })
        .filter(|s| !s.trim().is_empty())
        .map(|s| web::sanitize(&s))
        .unwrap_or_else(|| {
            src.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "song".into())
        });
    // Cover art embeds into MP3, FLAC and M4A; the other formats keep tags only.
    let mut cover = meta.and_then(|m| m.cover.as_deref()).filter(|_| matches!(f, 0 | 1 | 3));
    // WebP and AVIF are re-encoded to JPEG; JPEG and PNG are copied as they
    // are. If the copy fails the picture is re-encoded before being given up.
    let mut cover_copy = matches!(
        meta.and_then(|m| m.cover_kind),
        Some(ImageKind::Jpeg | ImageKind::Png)
    );
    // When the source already is the target format, copy the audio instead of
    // re-encoding it. That is much faster and loses nothing.
    let ext = src
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let mut copy_audio = matches!(
        (ext.as_str(), f),
        ("mp3", 0)
            | ("flac", 1)
            | ("wav", 2)
            | ("m4a", 3)
            | ("aac", 3)
            | ("mp4", 3)
            | ("m4b", 3)
            | ("ogg", 4)
            | ("oga", 4)
            | ("opus", 4)
            | ("aiff", 5)
            | ("aif", 5)
    );
    let probed = secs;
    let run = |dst: &Path,
               copy_audio: bool,
               cover: Option<&Path>,
               cover_codec: &str|
     -> Result<std::process::Output, String> {
        let mut c = engine();
        c.args([
            "-v",
            "error",
            "-nostdin",
            "-n",
            "-progress",
            "pipe:1",
            "-nostats",
            "-i",
        ])
        .arg(&src);
        if let Some(cover) = cover {
            c.arg("-i").arg(cover);
        }
        c.args(["-map", "0:a:0", "-map_metadata", "0"]);
        if copy_audio {
            c.args(["-c:a", "copy"]);
        } else {
            c.args(["-threads", "0", "-c:a", CODECS[f]]);
            if f == 4 {
                c.args(["-q:a", "7"]);
            }
            if matches!(f, 0 | 3) {
                c.args(["-b:a", q]);
            }
        }
        if let Some(m) = meta {
            for (k, v) in [
                ("title", &m.title),
                ("artist", &m.artist),
                ("album", &m.album),
                ("album_artist", &m.album_artist),
                ("track", &m.track),
                ("date", &m.year),
                ("genre", &m.genre),
            ] {
                if !v.is_empty() {
                    c.args(["-metadata", &format!("{k}={v}")]);
                }
            }
        }
        if f == 0 {
            // 2.4 is ffmpeg's default, but the Windows tag reader is happiest
            // with 2.3 and picks up nothing older. Reported as a cause of
            // missing cover art, so it is pinned.
            c.args(["-id3v2_version", "3"]);
        }
        if cover.is_some() {
            c.args(["-map", "1:v:0", "-c:v", cover_codec]);
            if f == 3 {
                c.args(["-disposition:v:0", "attached_pic"]);
            } else {
                // Without a picture type the frame reads as "Other", which
                // players skip; type 3 is "Cover (front)".
                c.args([
                    "-disposition:v:0",
                    "attached_pic",
                    "-metadata:s:v",
                    "comment=Cover (front)",
                ]);
            }
        }
        c.arg(dst);
        c.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = c.spawn().map_err(|e| e.to_string())?;
        let errors = child.stderr.take().map(|mut e| {
            std::thread::spawn(move || {
                let mut text = String::new();
                let _ = e.read_to_string(&mut text);
                text
            })
        });
        if let (Some(stdout), Some(secs)) = (child.stdout.take(), probed) {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some(p) = time_fraction(&line, secs) {
                    pct(p);
                }
            }
        }
        let status = child.wait().map_err(|e| e.to_string())?;
        let stderr = errors
            .map(|h| h.join().unwrap_or_default())
            .unwrap_or_default();
        Ok(std::process::Output {
            status,
            stdout: Vec::new(),
            stderr: stderr.into_bytes(),
        })
    };
    let mut attempt = 0;
    loop {
        let mut dst = dir.join(format!("{stem}.{}", FORM[f].to_lowercase()));
        let mut i = 1;
        while dst.exists() {
            dst = dir.join(format!("{stem} ({i}).{}", FORM[f].to_lowercase()));
            i += 1;
        }
        let codec = if cover_copy { "copy" } else { "mjpeg" };
        let out = run(&dst, copy_audio, cover, codec)?;
        if out.status.success() {
            pct(1.0);
            return Ok(dst);
        }
        let text = String::from_utf8_lossy(&out.stderr).into_owned();
        let _ = fs::remove_file(&dst);
        // Try again with the picture re-encoded, then without it, then
        // without the stream copy, and finally under another name if a
        // parallel song took this one.
        if cover.is_some() && cover_copy {
            cover_copy = false;
            continue;
        }
        if cover.is_some() {
            cover = None;
            continue;
        }
        if copy_audio {
            copy_audio = false;
            continue;
        }
        if attempt < 3 && text.to_lowercase().contains("exist") {
            attempt += 1;
            continue;
        }
        return Err(text);
    }
}

/// Unlocks a copy-protected song when its key is saved, then converts it.
#[allow(dead_code)]
fn convert_unlocked(
    src: &Path,
    dir: PathBuf,
    f: usize,
    q: &str,
    keys: &drm::Keys,
) -> Result<PathBuf, String> {
    convert_unlocked_progress(src, dir, f, q, keys, None, &|_| {})
}

fn convert_unlocked_progress(
    src: &Path,
    dir: PathBuf,
    f: usize,
    q: &str,
    keys: &drm::Keys,
    secs: Option<u64>,
    pct: &dyn Fn(f32),
) -> Result<PathBuf, String> {
    let clear = drm::prepare(src, keys)?;
    let unlocked = clear != src;
    let meta = unlocked.then(|| Meta {
        title: src
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "song".into()),
        artist: String::new(),
        album: String::new(),
        album_artist: String::new(),
        track: String::new(),
        year: String::new(),
        genre: String::new(),
        cover: None,
        cover_kind: None,
    });
    let probed = secs.or_else(|| web::audio_seconds(&clear));
    let out = convert_progress(clear.clone(), dir, f, q, meta.as_ref(), probed, pct);
    if unlocked {
        let _ = fs::remove_file(&clear);
    }
    out
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// The folder the program keeps its own small files in: settings and keys on
/// Windows live under AppData\Roaming, and under Application Support on macOS,
/// which is where a Mac app is expected to keep them.
fn config_dir() -> PathBuf {
    if let Some(base) = std::env::var_os("APPDATA") {
        return PathBuf::from(base).join("Soundloom");
    }
    if cfg!(target_os = "macos") {
        return home_dir()
            .join("Library")
            .join("Application Support")
            .join("Soundloom");
    }
    if let Some(base) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(base).join("Soundloom");
    }
    home_dir().join(".config").join("Soundloom")
}

// ---------------------------------------------------------------- services

/// The services the sidebar can list. Ids match `web::service_of`.
struct Service {
    id: &'static str,
    label: &'static str,
    url: &'static str,
    col: Color32,
}
const SERVICES: [Service; 12] = [
    Service { id: "spotify", label: "Spotify", url: "open.spotify.com", col: Color32::from_rgb(30, 185, 84) },
    Service { id: "apple", label: "Apple Music", url: "music.apple.com", col: Color32::from_rgb(232, 66, 92) },
    Service { id: "youtube", label: "YouTube Music", url: "music.youtube.com", col: Color32::from_rgb(224, 62, 62) },
    Service { id: "amazon", label: "Amazon Music", url: "music.amazon.com", col: Color32::from_rgb(38, 146, 193) },
    Service { id: "tidal", label: "TIDAL", url: "listen.tidal.com", col: Color32::from_rgb(40, 40, 44) },
    Service { id: "deezer", label: "Deezer", url: "www.deezer.com", col: Color32::from_rgb(155, 89, 220) },
    Service { id: "soundcloud", label: "SoundCloud", url: "soundcloud.com", col: Color32::from_rgb(232, 112, 40) },
    Service { id: "qobuz", label: "Qobuz", url: "play.qobuz.com", col: Color32::from_rgb(43, 106, 220) },
    Service { id: "pandora", label: "Pandora", url: "www.pandora.com", col: Color32::from_rgb(34, 88, 160) },
    Service { id: "iheart", label: "iHeartRadio", url: "www.iheart.com", col: Color32::from_rgb(200, 40, 60) },
    Service { id: "audiomack", label: "Audiomack", url: "www.audiomack.com", col: Color32::from_rgb(230, 160, 30) },
    Service { id: "bandcamp", label: "Bandcamp", url: "bandcamp.com", col: Color32::from_rgb(40, 150, 160) },
];

fn settings_path() -> PathBuf {
    config_dir().join("settings.json")
}

/// The repository releases are published to and updates are read from unless
/// the person points Settings somewhere else.
const RELEASE_REPO: &str = update::DEFAULT_REPO;

/// The small choices that are kept on this PC: opened services and whether
/// the output settings were left folded.
#[derive(Default)]
struct Prefs {
    services: BTreeSet<&'static str>,
    open: bool,
    output_open: bool,
    /// Whether each playlist is saved in its own subfolder.
    folders: bool,
    /// The dark look, kept so the window opens the way it was left.
    dark: bool,
    /// The order of the sidebar entries.
    side: Vec<SideItem>,
    /// Where updates are looked for: a shared folder or a web address.
    updates_from: String,
    updates_check: bool,
}

/// Reads the saved service list and the open/folded state.
fn load_settings() -> Prefs {
    match fs::read_to_string(settings_path()) {
        Ok(text) => parse_settings(&text),
        Err(_) => Prefs {
            output_open: true,
            folders: true,
            updates_from: RELEASE_REPO.to_string(),
            ..Default::default()
        },
    }
}

fn parse_settings(text: &str) -> Prefs {
    let mut prefs = Prefs {
        output_open: true,
        folders: true,
        ..Default::default()
    };
    // A hand-edited or Notepad-saved file may carry a byte-order mark, which
    // the JSON reader rejects.
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text.trim_start_matches('\u{feff}'))
    else {
        return prefs;
    };
    prefs.open = v["open"].as_bool().unwrap_or(false);
    prefs.output_open = v["output_open"].as_bool().unwrap_or(true);
    prefs.folders = v["folders"].as_bool().unwrap_or(true);
    prefs.dark = v["dark"].as_bool().unwrap_or(false);
    prefs.side = side_order_from(&json_words(&v["side"]));
    // A settings file written before this existed, or one with the field left
    // blank, gets the release repository; anything typed there still wins.
    let saved = v["updates"].as_str().unwrap_or("").trim();
    prefs.updates_from = if saved.is_empty() {
        RELEASE_REPO.to_string()
    } else {
        saved.to_string()
    };
    prefs.updates_check = v["updates_check"].as_bool().unwrap_or(true);
    if let Some(items) = v["services"].as_array() {
        for item in items {
            let Some(id) = item.as_str() else { continue };
            if let Some(s) = SERVICES.iter().find(|s| s.id == id) {
                prefs.services.insert(s.id);
            }
        }
    }
    prefs
}

/// Reads a list of strings out of a saved value, ignoring anything else.
fn json_words(v: &serde_json::Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn save_settings(
    services: &BTreeSet<&'static str>,
    open: bool,
    output_open: bool,
    folders: bool,
    dark: bool,
    side: &[String],
    updates: &str,
    updates_check: bool,
) {
    let path = settings_path();
    if fs::create_dir_all(path.parent().unwrap_or(Path::new("."))).is_err() {
        return;
    }
    let ids: Vec<&str> = SERVICES
        .iter()
        .filter(|s| services.contains(s.id))
        .map(|s| s.id)
        .collect();
    let text = serde_json::json!({ "services": ids, "open": open, "output_open": output_open, "folders": folders, "dark": dark, "side": side, "updates": updates, "updates_check": updates_check }).to_string();
    let _ = fs::write(path, text);
}

/// Where a song is saved: in a playlist's own subfolder when that is turned
/// on, otherwise straight in the output folder. Single songs always use the
/// output folder itself.
fn save_dir(root: &Path, playlist: Option<&str>, separate: bool) -> PathBuf {
    match (playlist, separate) {
        (Some(name), true) if !name.is_empty() => root.join(name),
        _ => root.to_path_buf(),
    }
}

/// Every song already sitting in `dir`, in name order. A player given one file
/// has a queue of one, so its Next button does nothing; the folder is used
/// instead of the single file.
fn folder_songs(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_audio(p))
        .collect();
    found.sort_by_key(|p| {
        p.file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default()
    });
    found
}

/// Writes a playlist into `dir`, so a media player keeps its Next and
/// Previous buttons usable. The clicked song goes first, then the songs
/// already in the folder, so the whole folder is the queue.
fn playlist_for(files: &[Track], dir: &Path, first: Option<&Path>) -> Option<PathBuf> {
    let mut queue: Vec<PathBuf> = Vec::new();
    let mut push = |p: &PathBuf| {
        if p.is_file() && !queue.iter().any(|q| q == p) {
            queue.push(p.clone());
        }
    };
    if let Some(first) = first {
        push(&first.to_path_buf());
    }
    // Songs from this run, in the order the person queued them.
    for t in files {
        if let Some(Ok(p)) = &t.result {
            if p.parent() == Some(dir) {
                push(p);
            }
        }
    }
    // Then anything else in the folder, including songs from earlier runs.
    for p in folder_songs(dir) {
        push(&p);
    }
    if queue.is_empty() {
        return None;
    }
    let mut text = String::from("#EXTM3U\n");
    for p in &queue {
        let Some(name) = p.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        let secs = files
            .iter()
            .find(|t| matches!(&t.result, Some(Ok(q)) if q == p))
            .and_then(|t| t.web.as_ref())
            .map(|w| w.duration)
            .unwrap_or(0);
        let title = files
            .iter()
            .find(|t| matches!(&t.result, Some(Ok(q)) if q == p))
            .map(|t| t.display_name())
            .unwrap_or_else(|| {
                p.file_stem()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            });
        text.push_str(&format!("#EXTINF:{secs},{title}\n{name}\n"));
    }
    let path = dir.join("Soundloop.m3u");
    fs::write(&path, text).ok()?;
    Some(path)
}

/// Opens a converted song through its folder playlist, so the player's Next
/// and Previous buttons stay available.
fn play_song(files: &[Track], p: &Path) {
    if let Some(dir) = p.parent() {
        if let Some(list) = playlist_for(files, dir, Some(p)) {
            open(&list);
            return;
        }
    }
    open(&p.to_path_buf());
}

/// Turns a worker message into a bar fraction. Downloads fill most of the bar,
/// conversion the rest, so the bar only moves forward.
fn phase_progress(old: f32, text: &str) -> f32 {
    let pct = text
        .split('%')
        .next()
        .and_then(|h| h.rsplit(|c: char| !c.is_ascii_digit()).next())
        .and_then(|n| n.parse::<f32>().ok())
        .map(|n| (n / 100.0).clamp(0.0, 1.0));
    if text.starts_with("Converting") {
        return 0.80 + 0.20 * pct.unwrap_or(0.0);
    }
    if text.starts_with("Adding song info") {
        return old.max(0.78);
    }
    if text.starts_with("Downloading") {
        return old.max(0.72 * pct.unwrap_or(0.05));
    }
    old.max(0.02)
}

fn default_music_dir() -> PathBuf {    let home = home_dir();
    let music = home.join("Music");
    if music.is_dir() {
        music
    } else {
        home
    }
}
fn existing_dir(mut p: PathBuf) -> Option<PathBuf> {
    loop {
        if p.is_dir() {
            return Some(p);
        }
        if !p.pop() {
            return None;
        }
    }
}
fn is_audio(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            let e = e.to_ascii_lowercase();
            AUDIO_EXTS.contains(&e.as_str())
        })
        .unwrap_or(false)
}
fn is_playlist(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| PLAYLIST_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}
fn decode_playlist(bytes: &[u8]) -> String {
    if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else if bytes.len() >= 2 && bytes[0] == 0xFE && bytes[1] == 0xFF {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|b| u16::from_be_bytes([b[0], b[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes)
            .trim_start_matches('\u{feff}')
            .to_string()
    }
}
fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
fn percent_decode(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(hi), Some(lo)) = (hex_digit(b[i + 1]), hex_digit(b[i + 2])) {
                out.push(hi * 16 + lo);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
fn playlist_entries(text: &str, ext: &str) -> Vec<String> {
    if ext.eq_ignore_ascii_case("pls") {
        let mut files: Vec<(usize, String)> = Vec::new();
        for line in text.lines() {
            let line = line.trim().trim_start_matches('\u{feff}');
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            let value = value.trim();
            let is_file_key = key
                .get(..4)
                .map(|p| p.eq_ignore_ascii_case("file"))
                .unwrap_or(false)
                && key
                    .get(4..)
                    .map(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit()))
                    .unwrap_or(false);
            if is_file_key && !value.is_empty() {
                let order = key[4..].parse::<usize>().unwrap_or(usize::MAX);
                files.push((order, value.to_string()));
            }
        }
        files.sort_by(|a, b| a.0.cmp(&b.0));
        files.into_iter().map(|(_, value)| value).collect()
    } else {
        text.lines()
            .filter_map(|line| {
                let s = line.trim().trim_start_matches('\u{feff}');
                if s.is_empty() || s.starts_with('#') {
                    None
                } else {
                    Some(s.to_string())
                }
            })
            .collect()
    }
}
fn clean_entry(raw: &str) -> &str {
    raw.trim().trim_matches('"').trim()
}
/// A playlist entry turned into a path for this system.
///
/// Playlists travel between machines and mix both conventions: Windows writes
/// `C:\Music\one.mp3` and `Music\one.mp3`, a Mac writes `/Users/me/one.mp3`.
/// Slashes are flattened to forward slashes first and, on Windows, turned back
/// into backslashes, so either style reaches the right file on either system.
fn native_path(text: &str) -> PathBuf {
    let flat = text.replace('\\', "/");
    #[cfg(windows)]
    {
        PathBuf::from(flat.replace('/', "\\"))
    }
    #[cfg(not(windows))]
    {
        PathBuf::from(flat)
    }
}

fn file_url_to_path(raw: &str) -> Option<PathBuf> {
    let lower = raw.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("file://")
        .map(|_| &raw["file://".len()..])?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let decoded = percent_decode(rest);
    let flat = decoded.replace('\\', "/");
    // A drive letter sits one character in from the leading slashes on
    // `file:///C:/music/x.mp3`, so it is looked for there. Without one the
    // path is a plain absolute Mac path and keeps its leading slash.
    let trimmed = flat.trim_start_matches('/');
    let is_drive = trimmed.as_bytes().get(1) == Some(&b':');
    // A drive path is only absolute on Windows once the leading slash is gone
    // and the backslashes are back. On a Mac nothing else starts with a letter
    // and a colon, so the path keeps its slash and stays absolute as it is.
    let candidate = if cfg!(windows) && is_drive {
        native_path(trimmed)
    } else {
        native_path(&flat)
    };
    if candidate.is_absolute() {
        Some(candidate)
    } else {
        None
    }
}

#[derive(Default)]
struct PlaylistRead {
    tracks: Vec<PathBuf>,
    missing: usize,
    skipped: usize,
    streams: usize,
}
fn read_playlist(path: &Path) -> Result<PlaylistRead, String> {
    if !is_playlist(path) {
        return Err("Choose a playlist file ending in .m3u, .m3u8, .pls, .csv, .tsv, .txt or .json.".to_string());
    }
    let bytes = fs::read(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "That playlist file no longer exists.".to_string(),
        std::io::ErrorKind::PermissionDenied => {
            "Windows didn't allow Soundloop to read that playlist file.".to_string()
        }
        _ => format!("The playlist couldn't be read ({e})."),
    })?;
    if bytes.len() > 8 * 1024 * 1024 {
        return Err("That playlist file is too large to read.".to_string());
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("m3u")
        .to_ascii_lowercase();
    let text = decode_playlist(&bytes);
    let base = path.parent().unwrap_or_else(|| Path::new("."));
    let mut out = PlaylistRead::default();
    let mut seen = BTreeSet::new();
    for raw in playlist_entries(&text, &ext) {
        let item = clean_entry(&raw);
        if item.is_empty() {
            continue;
        }
        let lower = item.to_ascii_lowercase();
        if lower.starts_with("http://")
            || lower.starts_with("https://")
            || lower.starts_with("mms://")
            || lower.starts_with("rtsp://")
            || lower.starts_with("ftp://")
        {
            out.streams += 1;
            continue;
        }
        let candidate = if lower.starts_with("file://") {
            match file_url_to_path(item) {
                Some(p) => p,
                None => {
                    out.skipped += 1;
                    continue;
                }
            }
        } else {
            let p = native_path(item);
            if p.is_absolute() {
                p
            } else {
                base.join(p)
            }
        };
        if !candidate.is_file() {
            out.missing += 1;
        } else if !is_audio(&candidate) {
            out.skipped += 1;
        } else if seen.insert(candidate.to_string_lossy().to_lowercase()) {
            out.tracks.push(candidate);
        }
    }
    Ok(out)
}
fn normalize_playlist_link(raw: &str) -> Result<String, String> {
    let s = raw
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .trim();
    if s.is_empty() {
        return Err("Paste a playlist link first.".to_string());
    }
    if s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(
            "That doesn't look like a playlist link. Paste the full link, with no spaces."
                .to_string(),
        );
    }
    let lower = s.to_ascii_lowercase();
    let url = if lower.starts_with("spotify:") {
        let parts: Vec<&str> = s.split(':').collect();
        let kind = parts.get(1).map(|v| v.to_ascii_lowercase()).unwrap_or_default();
        let id = parts.get(2).copied().unwrap_or("");
        if matches!(kind.as_str(), "playlist" | "album" | "track" | "artist")
            && !id.is_empty()
            && id.chars().all(|c| c.is_ascii_alphanumeric())
        {
            format!("https://open.spotify.com/{kind}/{id}")
        } else {
            return Err(
                "That Spotify link doesn't look complete. Copy the playlist link from Spotify and try again."
                    .to_string(),
            );
        }
    } else if lower.starts_with("https://") || lower.starts_with("http://") {
        s.to_string()
    } else if lower.contains('.') && !lower.contains("://") {
        format!("https://{s}")
    } else {
        return Err(
            "That doesn't look like a playlist link. Paste a full link such as https://open.spotify.com/playlist/..."
                .to_string(),
        );
    };
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or("");
    let host = rest.split('/').next().unwrap_or("");
    if host.len() < 3
        || !host.contains('.')
        || host.starts_with('.')
        || host.ends_with('.')
        || host.contains('@')
    {
        return Err("That doesn't look like a playlist link. Check the address and try again.".to_string());
    }
    Ok(url)
}
pub(crate) fn format_size(n: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let n = n as f64;
    if n >= GB {
        format!("{:.1} GB", n / GB)
    } else if n >= MB {
        format!("{:.1} MB", n / MB)
    } else if n >= KB {
        format!("{:.0} KB", n / KB)
    } else {
        format!("{} B", n as u64)
    }
}
fn short_name(name: &str, max: usize) -> String {
    if name.chars().count() <= max {
        name.to_string()
    } else {
        let mut out: String = name.chars().take(max.saturating_sub(3)).collect();
        out.push_str("...");
        out
    }
}
fn push_place(out: &mut Vec<(String, PathBuf)>, label: &str, path: PathBuf) {
    if path.is_dir() && !out.iter().any(|(l, p)| l == label && *p == path) {
        out.push((label.to_string(), path));
    }
}
fn quick_places() -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let home = home_dir();
    push_place(&mut out, "Home", home.clone());
    for (label, sub) in [
        ("Desktop", "Desktop"),
        ("Documents", "Documents"),
        ("Downloads", "Downloads"),
        ("Music", "Music"),
        ("Pictures", "Pictures"),
        ("Videos", "Videos"),
    ] {
        push_place(&mut out, label, home.join(sub));
    }
    if let Some(one) = std::env::var_os("OneDrive") {
        push_place(&mut out, "OneDrive", PathBuf::from(one));
    }
    if cfg!(windows) {
        for ch in 'C'..='Z' {
            let root = PathBuf::from(format!("{ch}:\\"));
            push_place(&mut out, &format!("{ch}:\\"), root);
        }
    } else {
        // macOS roots are / and the mounted volumes.
        push_place(&mut out, "Computer", PathBuf::from("/"));
        if let Ok(entries) = fs::read_dir("/Volumes") {
            let mut volumes: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            volumes.sort();
            for volume in volumes {
                let label = volume
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| volume.display().to_string());
                push_place(&mut out, &label, volume);
            }
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PickMode {
    Files,
    Folder,
    Playlist,
}
#[derive(Clone)]
struct Entry {
    name: String,
    path: PathBuf,
    is_dir: bool,
    size: u64,
}
fn readable_entries(dir: &Path) -> Result<Vec<Entry>, String> {
    let iter = fs::read_dir(dir).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => "You don't have permission to open this folder.".to_string(),
        std::io::ErrorKind::NotFound => "This folder no longer exists.".to_string(),
        _ => format!("The folder couldn't be read ({e})."),
    })?;
    let mut entries = Vec::new();
    for item in iter.flatten() {
        let path = item.path();
        let name = item.file_name().to_string_lossy().into_owned();
        let md = item.metadata().ok();
        let is_dir = md.as_ref().map(|m| m.is_dir()).unwrap_or(false);
        let size = md.as_ref().map(|m| if m.is_dir() { 0 } else { m.len() }).unwrap_or(0);
        entries.push(Entry {
            name,
            path,
            is_dir,
            size,
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(entries)
}

enum PickOutcome {
    None,
    Cancel,
    Files(Vec<PathBuf>, PathBuf),
    Folder(PathBuf),
    Playlist(PathBuf),
}
enum PickerUiAction {
    None,
    Close,
    Confirm,
}

struct Picker {
    mode: PickMode,
    dir: PathBuf,
    dir_input: String,
    entries: Vec<Entry>,
    selected: BTreeSet<PathBuf>,
    listing: Option<Receiver<(PathBuf, Result<Vec<Entry>, String>)>>,
    error: Option<String>,
    query: String,
    show_all: bool,
    scroll_to_top: bool,
    quick: Vec<(String, PathBuf)>,
}
impl Picker {
    fn new(mode: PickMode, start: PathBuf) -> Self {
        let quick = quick_places();
        let fallback = quick
            .first()
            .map(|(_, p)| p.clone())
            .unwrap_or_else(|| PathBuf::from("/"));
        let dir = existing_dir(start).unwrap_or(fallback);
        let mut picker = Self {
            mode,
            dir_input: dir.display().to_string(),
            dir,
            entries: Vec::new(),
            selected: BTreeSet::new(),
            listing: None,
            error: None,
            query: String::new(),
            show_all: false,
            scroll_to_top: true,
            quick,
        };
        picker.load();
        picker
    }
    fn title(&self) -> &'static str {
        match self.mode {
            PickMode::Files => "Add audio files",
            PickMode::Folder => "Choose output folder",
            PickMode::Playlist => "Open a playlist file",
        }
    }
    fn subtitle(&self) -> &'static str {
        match self.mode {
            PickMode::Files => "Pick one or more files. Your selection stays while you move between folders.",
            PickMode::Folder => "Pick the folder where converted files should be saved.",
            PickMode::Playlist => "Pick a local or exported playlist saved on your computer.",
        }
    }
    fn load(&mut self) {
        let dir = self.dir.clone();
        let (tx, rx) = channel();
        self.listing = Some(rx);
        self.error = None;
        self.entries.clear();
        self.scroll_to_top = true;
        std::thread::spawn(move || {
            let res = readable_entries(&dir);
            let _ = tx.send((dir, res));
        });
    }
    fn poll(&mut self) {
        let incoming = match &self.listing {
            Some(rx) => match rx.try_recv() {
                Ok(msg) => Some(msg),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    Some((self.dir.clone(), Err("The folder couldn't be read.".to_string())))
                }
            },
            None => return,
        };
        if let Some((dir, res)) = incoming {
            self.listing = None;
            if dir == self.dir {
                match res {
                    Ok(entries) => {
                        self.entries = entries;
                        self.error = None;
                    }
                    Err(err) => {
                        self.entries.clear();
                        self.error = Some(err);
                    }
                }
            }
        }
    }
    fn go(&mut self, path: PathBuf) {
        let dir = if path.is_file() {
            path.parent().map(Path::to_path_buf).unwrap_or(path)
        } else {
            path
        };
        self.dir = dir;
        self.dir_input = self.dir.display().to_string();
        self.query.clear();
        self.load();
    }
    fn go_typed(&mut self) {
        let raw = self.dir_input.trim().trim_matches('"').to_string();
        if raw.is_empty() {
            self.dir_input = self.dir.display().to_string();
            self.listing = None;
            self.entries.clear();
            self.error = Some("Type a folder path first.".to_string());
            return;
        }
        let path = PathBuf::from(raw);
        if path.is_dir() {
            self.go(path);
        } else if path.is_file() {
            if let Some(parent) = path.parent() {
                self.go(parent.to_path_buf());
            }
        } else {
            self.dir_input = self.dir.display().to_string();
            self.listing = None;
            self.entries.clear();
            self.error = Some("That folder doesn't exist. Check the path and try again.".to_string());
        }
    }
    fn retry(&mut self) {
        self.dir_input = self.dir.display().to_string();
        self.load();
    }
    fn ui(&mut self, ui: &mut Ui) -> PickerUiAction {
        ui.set_width(820.);
        let mut action = PickerUiAction::None;
        let mut nav: Option<PathBuf> = None;
        let mut go_input = false;
        let mut retry = false;

        ui.horizontal(|ui| {
            ui.label(RichText::new(self.title()).size(23.).strong().color(pal!(ink)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let close = ui
                    .add_sized(
                        [36., 32.],
                        Button::new(RichText::new("-").size(24.).strong().color(pal!(ink)))
                            .fill(pal!(soft))
                            .corner_radius(8),
                    )
                    .on_hover_text("Close");
                if close.clicked() {
                    action = PickerUiAction::Close;
                }
            });
        });
        ui.add_space(2.);
        ui.colored_label(pal!(gray), self.subtitle());
        ui.add_space(12.);

        ui.horizontal(|ui| {
            let up = self.dir.parent().map(Path::to_path_buf);
            if tiny_btn(ui, "Up", 70., up.is_some()) {
                if let Some(p) = up {
                    nav = Some(p);
                }
            }
            let edit_w = (ui.available_width() - 50.0 - ui.spacing().item_spacing.x).max(120.0);
            let te = ui.add_sized(
                [edit_w, 32.],
                TextEdit::singleline(&mut self.dir_input)
                    .hint_text("Type a folder path and press Enter")
                    .margin(Margin::symmetric(9, 6)),
            );
            let enter = te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if tiny_btn(ui, "Go", 48., true) || enter {
                go_input = true;
            }
        });
        ui.add_space(10.);

        let body_h = 374.0;
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(164., body_h), Layout::top_down(Align::LEFT), |ui| {
                ui.label(RichText::new("PLACES").size(11.).strong().color(pal!(gray)));
                ui.add_space(4.);
                ScrollArea::vertical()
                    .id_salt("picker-places")
                    .max_height(body_h - 20.)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let row_w = ui.available_width();
                        for (label, path) in &self.quick {
                            let active = self.dir == *path;
                            let (rect, resp) = ui.allocate_exact_size(vec2(row_w, 29.), Sense::click());
                            if active {
                                ui.painter().rect_filled(rect, 6, pal!(select));
                            } else if resp.hovered() {
                                ui.painter().rect_filled(rect, 6, pal!(soft));
                            }
                            ui.painter().text(
                                rect.left_center() + vec2(10., 0.),
                                Align2::LEFT_CENTER,
                                label,
                                FontId::proportional(13.5),
                                if active { pal!(accent) } else { pal!(ink) },
                            );
                            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                nav = Some(path.clone());
                            }
                        }
                    });
            });
            ui.add_space(12.);
            let (sep, _) = ui.allocate_exact_size(vec2(1., body_h - 6.), Sense::hover());
            ui.painter().rect_filled(sep, 0., pal!(border));
            ui.add_space(12.);

            let main_w = ui.available_width();
            ui.allocate_ui_with_layout(vec2(main_w, body_h), Layout::top_down(Align::LEFT), |ui| {
                ui.horizontal(|ui| {
                    let show_all_w = if self.mode == PickMode::Files { 126. } else { 0. };
                    let search_w = (ui.available_width() - show_all_w - 8.).max(120.);
                    ui.add_sized(
                        [search_w, 30.],
                        TextEdit::singleline(&mut self.query)
                            .hint_text(match self.mode {
                                PickMode::Files => "Filter this folder...",
                                PickMode::Folder => "Filter folders...",
                                PickMode::Playlist => "Filter playlists...",
                            })
                            .margin(Margin::symmetric(8, 5)),
                    );
                    if self.mode == PickMode::Files {
                        let before = self.show_all;
                        ui.checkbox(&mut self.show_all, RichText::new("Show all files").size(13.).color(pal!(gray)));
                        if before && !self.show_all {
                            self.selected.retain(|p| is_audio(p));
                        }
                    }
                });
                ui.add_space(8.);

                let list_w = ui.available_width();
                Frame::new()
                    .fill(pal!(paper))
                    .corner_radius(10)
                    .stroke(Stroke::new(1_f32, pal!(border)))
                    .inner_margin(6)
                    .show(ui, |ui| {
                        ui.set_width((list_w - 14.).max(120.));
                        let mut area = ScrollArea::vertical()
                            .id_salt("picker-list")
                            .max_height(324.)
                            .auto_shrink([false, false]);
                        if self.scroll_to_top {
                            area = area.vertical_scroll_offset(0.0);
                            self.scroll_to_top = false;
                        }
                        area.show(ui, |ui| {
                            ui.set_min_height(324.);
                            if self.listing.is_some() {
                                ui.add_space(112.);
                                ui.vertical_centered(|ui| {
                                    ui.spinner();
                                    ui.add_space(8.);
                                    ui.label(RichText::new("Opening folder...").size(14.).color(pal!(gray)));
                                });
                            } else if let Some(err) = &self.error {
                                let err = err.clone();
                                ui.add_space(96.);
                                ui.vertical_centered(|ui| {
                                    ui.label(RichText::new("Couldn't open this folder").size(16.).strong().color(pal!(ink)));
                                    ui.add_space(4.);
                                    ui.label(RichText::new(err).size(13.5).color(pal!(gray)));
                                    ui.add_space(10.);
                                    if tiny_btn(ui, "Try again", 104., true) {
                                        retry = true;
                                    }
                                });
                            } else {
                                let q = self.query.trim().to_lowercase();
                                let rows: Vec<Entry> = self
                                    .entries
                                    .iter()
                                    .filter(|e| {
                                        if self.mode == PickMode::Folder && !e.is_dir {
                                            return false;
                                        }
                                        if self.mode == PickMode::Files
                                            && !e.is_dir
                                            && !self.show_all
                                            && !is_audio(&e.path)
                                        {
                                            return false;
                                        }
                                        if self.mode == PickMode::Playlist
                                            && !e.is_dir
                                            && !is_playlist(&e.path)
                                        {
                                            return false;
                                        }
                                        q.is_empty() || e.name.to_lowercase().contains(&q)
                                    })
                                    .cloned()
                                    .collect();
                                if rows.is_empty() {
                                    ui.add_space(104.);
                                    ui.vertical_centered(|ui| {
                                        let msg = if !q.is_empty() {
                                            "Nothing matches your filter."
                                        } else {
                                            match self.mode {
                                                PickMode::Folder => "No folders here.",
                                                PickMode::Playlist => "No playlists here.",
                                                PickMode::Files => "No folders or audio files here.",
                                            }
                                        };
                                        ui.label(RichText::new(msg).size(15.).color(pal!(ink)));
                                        if self.mode == PickMode::Files && !self.show_all {
                                            ui.add_space(4.);
                                            ui.label(
                                                RichText::new("Tick \"Show all files\" to see every file.")
                                                    .size(13.)
                                                    .color(pal!(gray)),
                                            );
                                        } else if self.mode == PickMode::Playlist {
                                            ui.add_space(4.);
                                            ui.label(
                                                RichText::new("Look for files ending in .m3u, .m3u8, .pls, .csv, .tsv, .txt or .json.")
                                                    .size(13.)
                                                    .color(pal!(gray)),
                                            );
                                        }
                                    });
                                } else {
                                    for e in rows {
                                        let row_w = ui.available_width();
                                        let (rect, resp) = ui.allocate_exact_size(vec2(row_w, 32.), Sense::click());
                                        let selected = !e.is_dir && self.selected.contains(&e.path);
                                        if selected {
                                            ui.painter().rect_filled(rect, 6, pal!(select));
                                        } else if resp.hovered() {
                                            ui.painter().rect_filled(rect, 6, pal!(soft));
                                        }
                                        let left = rect.left_center() + vec2(10., 0.);
                                        let max_chars = (((rect.width() - 116.) / 7.6).floor() as usize).max(12);
                                        let shown = short_name(&e.name, max_chars);
                                        if e.is_dir {
                                            let c = left + vec2(8., 0.);
                                            ui.painter().rect_filled(
                                                Rect::from_min_size(c + vec2(-8., -4.), vec2(16., 11.)),
                                                2,
                                                pal!(folder),
                                            );
                                            ui.painter().rect_filled(
                                                Rect::from_min_size(c + vec2(-8., -8.), vec2(8., 6.)),
                                                2,
                                                pal!(folder),
                                            );
                                            ui.painter().text(
                                                left + vec2(28., 0.),
                                                Align2::LEFT_CENTER,
                                                shown,
                                                FontId::proportional(14.5),
                                                pal!(ink),
                                            );
                                            ui.painter().text(
                                                rect.right_center() - vec2(10., 0.),
                                                Align2::RIGHT_CENTER,
                                                "…",
                                                FontId::proportional(18.),
                                                pal!(gray),
                                            );
                                        } else {
                                            let cb = Rect::from_center_size(left + vec2(8., 0.), vec2(16., 16.));
                                            if selected {
                                                ui.painter().rect_filled(cb, 4, pal!(accent));
                                                ui.painter().line_segment(
                                                    [cb.left_center() + vec2(3.5, 0.5), cb.center() + vec2(-1., 4.5)],
                                                    Stroke::new(2_f32, pal!(paper)),
                                                );
                                                ui.painter().line_segment(
                                                    [cb.center() + vec2(-1., 4.5), cb.right_center() + vec2(-3., -4.)],
                                                    Stroke::new(2_f32, pal!(paper)),
                                                );
                                            } else {
                                                ui.painter().rect_stroke(cb, 4, Stroke::new(1.3_f32, pal!(gray)), StrokeKind::Inside);
                                            }
                                            let audio = match self.mode {
                                                PickMode::Playlist => is_playlist(&e.path),
                                                _ => is_audio(&e.path),
                                            };
                                            ui.painter().text(
                                                left + vec2(28., 0.),
                                                Align2::LEFT_CENTER,
                                                shown,
                                                FontId::proportional(14.5),
                                                if audio { pal!(ink) } else { pal!(gray) },
                                            );
                                            ui.painter().text(
                                                rect.right_center() - vec2(10., 0.),
                                                Align2::RIGHT_CENTER,
                                                format_size(e.size),
                                                FontId::proportional(12.5),
                                                pal!(gray),
                                            );
                                        }
                                        let resp = resp.on_hover_cursor(if e.is_dir {
                                            CursorIcon::PointingHand
                                        } else {
                                            CursorIcon::Default
                                        });
                                        if resp.clicked() {
                                            if e.is_dir {
                                                nav = Some(e.path.clone());
                                            } else if self.mode == PickMode::Playlist {
                                                self.selected.clear();
                                                self.selected.insert(e.path.clone());
                                            } else if self.selected.contains(&e.path) {
                                                self.selected.remove(&e.path);
                                            } else {
                                                self.selected.insert(e.path.clone());
                                            }
                                        }
                                    }
                                }
                            }
                        });
                    });
            });
        });

        ui.add_space(14.);
        let selected_count = self.selected.len();
        let can_confirm = self.listing.is_none()
            && self.error.is_none()
            && match self.mode {
                PickMode::Files => selected_count > 0,
                PickMode::Folder => true,
                PickMode::Playlist => selected_count == 1,
            };
        ui.horizontal(|ui| {
            let info = match self.mode {
                PickMode::Files => {
                    if selected_count == 0 {
                        "Click files to select them. Click folders to open them.".to_string()
                    } else {
                        format!(
                            "{selected_count} file{} selected",
                            if selected_count == 1 { "" } else { "s" }
                        )
                    }
                }
                PickMode::Folder => "Open folders to find the right place, then choose this folder.".to_string(),
                PickMode::Playlist => {
                    if selected_count == 0 {
                        "Click a playlist file to choose it. Click folders to open them.".to_string()
                    } else {
                        "1 playlist selected".to_string()
                    }
                }
            };
            ui.label(RichText::new(info).size(13.).color(pal!(gray)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = match self.mode {
                    PickMode::Files => format!("Add selected ({selected_count})"),
                    PickMode::Folder => "Choose this folder".to_string(),
                    PickMode::Playlist => "Import playlist".to_string(),
                };
                if action_btn(ui, &label, 172., true, can_confirm) {
                    action = PickerUiAction::Confirm;
                }
                ui.add_space(6.);
                if action_btn(ui, "Cancel", 92., false, true) {
                    action = PickerUiAction::Close;
                }
            });
        });

        if go_input {
            self.go_typed();
        } else if let Some(path) = nav {
            self.go(path);
        }
        if retry {
            self.retry();
        }
        action
    }
}
fn show_picker_modal(ctx: &Context, picker: &mut Picker) -> PickOutcome {
    let modal = Modal::new(Id::new("soundloom-file-picker"))
        .backdrop_color(Color32::from_black_alpha(150))
        .frame(
            Frame::new()
                .fill(pal!(paper))
                .inner_margin(22)
                .corner_radius(14)
                .stroke(Stroke::new(1_f32, pal!(border))),
        )
        .show(ctx, |ui| picker.ui(ui));
    match modal.inner {
        PickerUiAction::Confirm => match picker.mode {
            PickMode::Files => PickOutcome::Files(picker.selected.iter().cloned().collect(), picker.dir.clone()),
            PickMode::Folder => PickOutcome::Folder(picker.dir.clone()),
            PickMode::Playlist => PickOutcome::Playlist(
                picker
                    .selected
                    .iter()
                    .next()
                    .cloned()
                    .unwrap_or_else(|| picker.dir.clone()),
            ),
        },
        PickerUiAction::Close => PickOutcome::Cancel,
        PickerUiAction::None => {
            if modal.should_close() {
                PickOutcome::Cancel
            } else {
                PickOutcome::None
            }
        }
    }
}
#[derive(Default)]
struct PlaylistDialog {
    focused_once: bool,
    link: String,
    status: Option<(bool, String)>,
}
enum PlaylistAction {
    None,
    Close,
    ChooseFile,
    AddAudio,
    Review,
    Import(String),
}
fn show_playlist_dialog(
    ctx: &Context,
    dlg: &mut PlaylistDialog,
    has_files: bool,
    import: Option<&ImportState>,
) -> PlaylistAction {
    let mut next = PlaylistAction::None;
    let mut open_clicked = false;
    let mut import_clicked = false;
    let mut choose_clicked = false;
    let mut close_clicked = false;
    let importing = import.is_some_and(|s| s.running);
    let modal = Modal::new(Id::new("soundloom-playlist-dialog"))
        .backdrop_color(Color32::from_black_alpha(150))
        .frame(
            Frame::new()
                .fill(pal!(paper))
                .inner_margin(22)
                .corner_radius(14)
                .stroke(Stroke::new(1_f32, pal!(border))),
        )
        .show(ctx, |ui| {
            ui.set_width(624.);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Import a playlist")
                        .size(23.)
                        .strong()
                        .color(pal!(ink)),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let close = ui
                        .add_sized(
                            [36., 32.],
                            Button::new(
                                RichText::new("-").size(24.).strong().color(pal!(ink)),
                            )
                            .fill(pal!(soft))
                            .corner_radius(8),
                        )
                        .on_hover_text("Close");
                    if close.clicked() {
                        close_clicked = true;
                    }
                });
            });
            ui.add_space(2.);
            ui.label("1. Paste a playlist, album or song link - Spotify, YouTube (songs and videos), Apple Music and more.");
            ui.label("2. Click Import songs - the track list is read straight from the link.");
            ui.label("3. Click Download & convert to save the songs in your format and folder.");
            ui.label("Every saved song keeps its title, artist, album, year, track number and genre, with front-cover art that Windows shows.");
            ui.add_space(10.);
            ui.horizontal(|ui| {
                if action_btn(ui, "Add audio files", 150., true, true) {
                    next = PlaylistAction::AddAudio;
                }
                if action_btn(ui, "Load playlist file", 160., false, true) {
                    choose_clicked = true;
                }
                if has_files && action_btn(ui, "Review songs", 145., false, true) {
                    next = PlaylistAction::Review;
                }
            });
            ui.add_space(6.);
            ui.small("M3U, M3U8 and PLS load local songs. CSV, TSV and tab-separated TXT match titles to audio you add first.");
            if ui.link("Get Spotify account data").clicked() {
                ctx.open_url(OpenUrl::new_tab("https://www.spotify.com/account/privacy/"));
            }
            ui.label("Spotify: add your own audio, then load Playlist JSON from the extracted account data to match songs. The export contains titles only.");
            ui.add_space(12.);
            ui.separator();
            ui.add_space(10.);
            ui.label(
                RichText::new("STREAMING LINK  /  IMPORT & DOWNLOAD")
                    .size(11.5)
                    .strong()
                    .color(pal!(gray)),
            );
            ui.add_space(6.);
            ui.horizontal(|ui| {
                let bw = 138.;
                let w = (ui.available_width() - bw - 78. - 2. * ui.spacing().item_spacing.x).max(200.);
                let te = ui.add_sized(
                    [w, 36.],
                    TextEdit::singleline(&mut dlg.link)
                        .hint_text("https://link-to-playlist-or-song (Spotify, YouTube, Apple Music, ?)")
                        .margin(Margin::symmetric(10, 8)),
                );
                if !dlg.focused_once {
                    te.request_focus();
                    dlg.focused_once = true;
                }
                if te.changed() {
                    dlg.status = None;
                }
                let enter = te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let mut paste = action_btn(ui, "Paste", 78., false, true);
                te.context_menu(|ui| {
                    if ui.button("Paste playlist link").clicked() {
                        paste = true;
                        ui.close_menu();
                    }
                });
                if paste {
                    match arboard::Clipboard::new().and_then(|mut cb| cb.get_text()) {
                        Ok(text) if !text.trim().is_empty() => {
                            dlg.link = text.trim().to_owned();
                            dlg.status = None;
                        }
                        _ => dlg.status = Some((false, "Couldn't read a link. Copy the playlist URL and try Paste again.".into())),
                    }
                    te.request_focus();
                }
                if action_btn(ui, "Import songs", 124., true, !importing) || enter {
                    import_clicked = true;
                }
                if action_btn(ui, "Open in browser", bw, false, true) {
                    open_clicked = true;
                }
            });
            ui.add_space(9.);
            Frame::new()
                .fill(pal!(warn_bg))
                .stroke(Stroke::new(1_f32, pal!(warn_line)))
                .corner_radius(8)
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(
                            "Soundloop reads the track list from the link and fetches each song: the service's own free copy when it offers one, otherwise the best full copy available (found with the bundled download engine). Every saved song keeps its title, artist, album and cover art.",
                        )
                        .size(13.)
                        .color(pal!(warn_ink)),
                    );
                });
            if let Some(st) = import {
                ui.add_space(9.);
                let (bg, fg) = match (st.ok, st.running) {
                    (_, true) => (
                        pal!(pale),
                        Color32::from_rgb(43, 106, 220),
                    ),
                    (Some(true), false) => (
                        pal!(good_bg),
                        pal!(good_ink),
                    ),
                    _ => (
                        pal!(bad_bg),
                        pal!(bad_ink),
                    ),
                };
                Frame::new()
                    .fill(bg)
                    .corner_radius(7)
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                            ui.label(RichText::new(&st.text).size(13.).color(fg));
                        });
                }
                if let Some((ok, msg)) = &dlg.status {
                    ui.add_space(9.);
                    let (bg, fg) = if *ok {
                        (
                            pal!(good_bg),
                            pal!(good_ink),
                        )
                    } else {
                        (
                            pal!(bad_bg),
                            pal!(bad_ink),
                        )
                    };
                    Frame::new()
                        .fill(bg)
                        .corner_radius(7)
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(msg).size(13.).color(fg));
                        });
                }


            });
        if import_clicked {
            match normalize_playlist_link(&dlg.link) {
                Ok(url) => next = PlaylistAction::Import(url),
                Err(err) => dlg.status = Some((false, err)),
            }
        }
        if open_clicked {
            match normalize_playlist_link(&dlg.link) {
                Ok(url) => {
                    ctx.open_url(OpenUrl::new_tab(url.clone()));
                    dlg.status = Some((true, "Browser requested. To fetch the songs themselves, click Import songs instead.".into()));
                }
                Err(err) => dlg.status = Some((false, err)),
            }
        }
        if choose_clicked {
            PlaylistAction::ChooseFile
        } else if close_clicked || modal.should_close() {
            PlaylistAction::Close
        } else {
            next
        }
    }
    /// The entries of the PLAYLISTS part of the sidebar, in the order they are
    /// drawn. The order can be changed in Settings and is kept on this PC.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum SideItem {
        Song,
        Playlist,
        Transfer,
        Video,
        Player,
    }

    impl SideItem {
        /// The label the sidebar shows.
        fn label(self) -> &'static str {
            match self {
                SideItem::Song => "+  Import song…",
                SideItem::Playlist => "+  Import playlist…",
                SideItem::Transfer => "+  Transfer playlist…",
                SideItem::Video => "+  Import YouTube video…",
                SideItem::Player => "\u{266A}  Send to player…",
            }
        }
        /// The name kept in the saved settings, and the name the tests use.
        fn key(self) -> &'static str {
            match self {
                SideItem::Song => "song",
                SideItem::Playlist => "playlist",
                SideItem::Transfer => "transfer",
                SideItem::Video => "video",
                SideItem::Player => "player",
            }
        }
        fn from_key(key: &str) -> Option<SideItem> {
            Some(match key {
                "song" => SideItem::Song,
                "playlist" => SideItem::Playlist,
                "transfer" => SideItem::Transfer,
                "video" => SideItem::Video,
                "player" => SideItem::Player,
                _ => return None,
            })
        }
    }

    /// The order a fresh install uses: the video import sits under Transfer.
    const SIDE_ORDER: [SideItem; 5] = [
        SideItem::Song,
        SideItem::Playlist,
        SideItem::Transfer,
        SideItem::Video,
        SideItem::Player,
    ];

    /// Turns a saved list into a usable order: unknown names are dropped and any
    /// entry the saved list is missing is appended, so a new entry always shows.
    fn side_order_from(saved: &[String]) -> Vec<SideItem> {
        let mut out = Vec::new();
        for key in saved {
            if let Some(item) = SideItem::from_key(key) {
                if !out.contains(&item) {
                    out.push(item);
                }
            }
        }
        for item in SIDE_ORDER {
            if !out.contains(&item) {
                out.push(item);
            }
        }
        out
    }

    /// The order after `from` is dropped onto the `onto` row, above it or below
    /// it. Used by both the drag and the tests.
    fn moved_to(order: &[SideItem], from: usize, onto: usize, below: bool) -> Vec<SideItem> {
        let mut next = order.to_vec();
        if from >= next.len() || onto >= next.len() {
            return next;
        }
        // Dropping a row on itself changes nothing.
        if from == onto {
            return next;
        }
        let moved = next.remove(from);
        // Once the carried row is out, everything after it has shifted up one, so
        // a target further down counts from one place earlier.
        let base = if from < onto { onto - 1 } else { onto };
        let at = if below { base + 1 } else { base };
        next.insert(at.min(next.len()), moved);
        next
    }

    fn side_order_keys(order: &[SideItem]) -> Vec<String> {
        order.iter().map(|i| i.key().to_string()).collect()
    }

    /// Set a moment after startup when the automatic look is due.
static AUTO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The Check for updates window.
    #[derive(Default)]
    struct UpdateDialog {
        /// What the last look found, if anything.
        found: Option<update::Manifest>,
        /// A line under the field, usually an error.
        status: Option<(bool, String)>,
        looking: bool,
        /// The update was fetched and the swap is under way.
        swapping: bool,
    }

    /// Draws Check for updates: where to look, what was found, and the install
    /// button for a found update.
    fn show_updates(ctx: &Context, dlg: &mut UpdateDialog, from: &mut String) -> u8 {
        let mut out = 0;
        let mut close = false;
        let mut look = false;
        let mut install = false;
        let this = env!("CARGO_PKG_VERSION");
        let modal = Modal::new(Id::new("check-updates"))
            .backdrop_color(Color32::from_black_alpha(120))
            .frame(
                Frame::new()
                    .fill(pal!(paper))
                    .inner_margin(22)
                    .corner_radius(12)
                    .stroke(Stroke::new(1_f32, pal!(border))),
            )
            .show(ctx, |ui| {
                ui.set_width(430.);
                ui.label(RichText::new("Check for updates").size(19.).strong().color(pal!(ink)));
                ui.label(
                    RichText::new(format!(
                        "This copy is version {this}. An update comes from a shared folder or a web address that holds a version.json."
                    ))
                    .size(12.5)
                    .color(pal!(gray)),
                );
                ui.add_space(10.);
                ui.label(RichText::new("Look in").size(12.5).color(pal!(gray)));
                ui.add(
                    TextEdit::singleline(from)
                        .hint_text("owner/name, or \\\\server\\share\\soundloop")
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(8.);
                if let Some((good, text)) = &dlg.status {
                    ui.label(
                        RichText::new(text)
                            .size(12.5)
                            .color(if *good { pal!(good) } else { pal!(bad) }),
                    );
                }
                if let Some(m) = dlg.found.clone() {
                    let newer = update::is_newer(&m.version, this);
                    ui.add_space(2.);
                    ui.label(
                        RichText::new(if newer {
                            format!("Version {} is there.", m.version)
                        } else {
                            format!("Version {} is there; this copy already has the same or a later one.", m.version)
                        })
                        .size(13.5)
                        .strong()
                        .color(if newer { pal!(ink) } else { pal!(gray) }),
                    );
                    if !m.notes.is_empty() {
                        ui.label(RichText::new(&m.notes).size(12.5).color(pal!(gray)));
                    }
                    if newer && update::is_installed() {
                        ui.add_space(8.);
                        if action_btn(ui, "Download and restart", 200., true, !dlg.swapping) {
                            install = true;
                        }
                    }
                    if newer && !update::is_installed() {
                        ui.small("Updates in place only work for an installed copy; read the folder with Soundloop Setup instead.");
                    }
                }
                if dlg.swapping {
                    ui.add_space(6.);
                    ui.label(RichText::new("Putting the update in place\u{2026}").size(12.5).color(pal!(gray)));
                }
                ui.add_space(12.);
                ui.horizontal(|ui| {
                    if action_btn(ui, "Check now", 120., false, !dlg.looking) {
                        look = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if action_btn(ui, "Close", 96., false, true) {
                            close = true;
                        }
                    });
                });
            });
        if look {
            out |= 1;
        }
        if install {
            out |= 2;
        }
        if close || modal.should_close() {
            out |= 4;
        }
        out
    }

    /// Which of the two import tabs is showing.
    #[derive(Clone, Copy, Debug, PartialEq, Default)]
    enum ImportTab {
        #[default]
        Song,
        /// A YouTube link kept as a video file.
        Video,
    }

    struct SongDialog {
        focused_once: bool,
        text: String,
        status: Option<(bool, String)>,
        tab: ImportTab,
    }

    impl Default for SongDialog {
        fn default() -> Self {
            SongDialog {
                focused_once: false,
                text: String::new(),
                status: None,
                tab: ImportTab::Song,
            }
        }
    }
    enum SongAction {
        None,
        Close,
        Import(String),
        /// The link is a YouTube one and a video file was asked for.
        ImportVideo(String),
    }
    /// True when the typed text points at YouTube, the only service a video file
    /// can come from.
    fn youtube_link(text: &str) -> bool {
        let t = text.to_ascii_lowercase();
        (t.contains("youtube.com") || t.contains("youtu.be")) && !t.contains("music.youtube.com/s")
    }

    fn show_song_dialog(
        ctx: &Context,
        dlg: &mut SongDialog,
        import: Option<&ImportState>,
        adding: bool,
    ) -> SongAction {
        let mut next = SongAction::None;
        let mut import_clicked = false;
        let mut import_video = false;
        let mut paste_clicked = false;
        let mut close_clicked = false;
        let mut open_clicked = false;
        let running = import.is_some_and(|s| s.running);
        let video_tab = dlg.tab == ImportTab::Video;
        let heading = if adding {
            "Add a song to the playlist"
        } else if video_tab {
            "Import a YouTube video"
        } else {
            "Import a song"
        };
        let modal = Modal::new(Id::new("soundloom-song-dialog"))
            .backdrop_color(Color32::from_black_alpha(150))
            .frame(
                Frame::new()
                    .fill(pal!(paper))
                    .inner_margin(22)
                    .corner_radius(14)
                    .stroke(Stroke::new(1_f32, pal!(border))),
            )
            .show(ctx, |ui| {
                ui.set_width(560.);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(heading).size(23.).strong().color(pal!(ink)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let close = ui
                            .add_sized(
                                [36., 32.],
                                Button::new(RichText::new("-").size(24.).strong().color(pal!(ink)))
                                    .fill(pal!(soft))
                                    .corner_radius(8),
                            )
                            .on_hover_text("Close");
                        if close.clicked() {
                            close_clicked = true;
                        }
                        if ui
                            .add(
                                Button::new(RichText::new("Open in browser").size(12.5).color(pal!(accent)))
                                    .frame(false),
                            )
                            .on_hover_text("Open the song's own page in your browser")
                            .clicked()
                        {
                            open_clicked = true;
                        }
                    });
                });
                ui.add_space(6.);
                if !adding {
                    ui.horizontal(|ui| {
                        tab_btn(ui, &mut dlg.tab, ImportTab::Song, "Song", 96.);
                        tab_btn(ui, &mut dlg.tab, ImportTab::Video, "YouTube video", 132.);
                    });
                    ui.add_space(10.);
                }
                if adding {
                    ui.label("1. Paste a link to one song, or type its name as Artist - Title.");
                    ui.label("2. Click Add to queue: the song joins the playlist that is converting now.");
                    ui.label("3. It is saved in the same playlist folder, then the rest carries on.");
                } else if video_tab {
                    ui.label("1. Paste a YouTube video link.");
                    ui.label("2. Click Import video - it joins your songs like any other.");
                    ui.label("3. Click Download & convert: the file is saved as .mp4 with its picture, without converting.");
                } else {
                    ui.label("1. Paste a link to one song - Spotify, YouTube, Apple Music and more - or type its name as Artist - Title.");
                    ui.label("2. Click Import song - the song is placed with your other songs.");
                    ui.label("3. Click Download & convert to save it in your format and folder.");
                }
                ui.add_space(10.);
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 78. - 132. - 2. * ui.spacing().item_spacing.x).max(160.);
                    let te = ui.add_sized(
                        [w, 36.],
                        TextEdit::singleline(&mut dlg.text)
                            .hint_text(if video_tab {
                                "https://www.youtube.com/watch?v=…"
                            } else {
                                "https://song-link or Artist - Title"
                            })
                            .margin(Margin::symmetric(10, 8)),
                    );
                    if !dlg.focused_once {
                        te.request_focus();
                        dlg.focused_once = true;
                    }
                    if te.changed() {
                        dlg.status = None;
                    }
                    let enter = te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    te.context_menu(|ui| {
                        if ui.button("Paste song link").clicked() {
                            paste_clicked = true;
                            ui.close_menu();
                        }
                    });
                    if action_btn(ui, "Paste", 78., false, !running) {
                        paste_clicked = true;
                    }
                    let go = if adding || video_tab {
                        "Add to queue"
                    } else {
                        "Import song"
                    };
                    let go = if adding {
                        go
                    } else if video_tab {
                        "Import video"
                    } else {
                        go
                    };
                    if action_btn(ui, go, 132., true, !running) || (enter && !running) {
                        import_clicked = true;
                        import_video = video_tab;
                    }
                });
                if video_tab {
                    ui.add_space(6.);
                    if youtube_link(&dlg.text) {
                        ui.small("The picture and sound are kept exactly as they come.");
                    } else {
                        ui.small("Paste a YouTube video link. A YouTube Music link works too, but gives the audio track only.");
                    }
                }
                ui.add_space(8.);
                ui.small("Songs found by name keep their exact title, artist, album, year and front-cover art. A song that exists nowhere in full still comes back as its short official preview.");
                if let Some(st) = import {
                    ui.add_space(9.);
                    let (bg, fg) = match (st.ok, st.running) {
                        (_, true) => (
                            pal!(pale),
                            Color32::from_rgb(43, 106, 220),
                        ),
                        (Some(true), false) => (
                            pal!(good_bg),
                            pal!(good_ink),
                        ),
                        _ => (
                            pal!(bad_bg),
                            pal!(bad_ink),
                        ),
                    };
                    Frame::new()
                        .fill(bg)
                        .corner_radius(7)
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(&st.text).size(13.).color(fg));
                        });
                }
                if let Some((ok, msg)) = &dlg.status {
                    ui.add_space(9.);
                    let (bg, fg) = if *ok {
                        (
                            pal!(good_bg),
                            pal!(good_ink),
                        )
                    } else {
                        (
                            pal!(bad_bg),
                            pal!(bad_ink),
                        )
                    };
                    Frame::new()
                        .fill(bg)
                        .corner_radius(7)
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(msg).size(13.).color(fg));
                        });
                }
            });
        if paste_clicked {
            match arboard::Clipboard::new().and_then(|mut cb| cb.get_text()) {
                Ok(text) if !text.trim().is_empty() => {
                    dlg.text = text.trim().to_owned();
                    dlg.status = None;
                }
                _ => {
                    dlg.status = Some((
                        false,
                        "Couldn't read anything. Copy a song link or its name and try Paste again.".into(),
                    ))
                }
            }
        }
        if import_clicked {
            let text = dlg.text.trim().trim_matches(|c| c == '"' || c == '\'').trim();
            if text.is_empty() {
                dlg.status = Some((false, "Type a song name or paste a link first.".into()));
            } else if web::looks_like_link(text) {
                match normalize_playlist_link(text) {
                    Ok(url) => {
                        next = if import_video {
                            SongAction::ImportVideo(url)
                        } else {
                            SongAction::Import(url)
                        }
                    }
                    Err(err) => dlg.status = Some((false, err)),
                }
            } else {
                next = SongAction::Import(text.to_string());
            }
        }
        if open_clicked {
            let text = dlg.text.trim();
            if web::looks_like_link(text) {
                match normalize_playlist_link(text) {
                    Ok(url) => {
                        ctx.open_url(OpenUrl::new_tab(url));
                        dlg.status = Some((
                            true,
                            "Browser requested. To fetch the song itself, click Import song instead.".into(),
                        ));
                    }
                    Err(err) => dlg.status = Some((false, err)),
                }
            } else {
                let q = if text.is_empty() {
                    "music".to_string()
                } else {
                    text.to_string()
                };
                ctx.open_url(OpenUrl::new_tab(format!(
                    "https://music.youtube.com/search?q={}",
                    web::urlencode(&q)
                )));
                dlg.status = Some((
                    true,
                    "Browser requested. To fetch the song itself, click Import song instead.".into(),
                ));
            }
        }
        if close_clicked || modal.should_close() {
            SongAction::Close
        } else {
            next
        }
    }
    struct TransferDialog {
        focused_once: bool,
        link: String,
        target: usize,
        status: Option<(bool, String)>,
    }
    impl Default for TransferDialog {
        fn default() -> Self {
            TransferDialog {
                focused_once: false,
                link: String::new(),
                target: 0,
                status: None,
            }
        }
    }
    enum TransferAction {
        None,
        Close,
        Go(String),
    }
    fn show_transfer_dialog(
        ctx: &Context,
        dlg: &mut TransferDialog,
        state: Option<&ImportState>,
    ) -> TransferAction {
        let mut next = TransferAction::None;
        let mut go = false;
        let mut paste = false;
        let mut close_clicked = false;
        let running = state.is_some_and(|s| s.running);
        let modal = Modal::new(Id::new("soundloom-transfer-dialog"))
            .backdrop_color(Color32::from_black_alpha(150))
            .frame(
                Frame::new()
                    .fill(pal!(paper))
                    .inner_margin(22)
                    .corner_radius(14)
                    .stroke(Stroke::new(1_f32, pal!(border))),
            )
            .show(ctx, |ui| {
                ui.set_width(624.);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Transfer a playlist")
                            .size(23.)
                            .strong()
                            .color(pal!(ink)),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let close = ui
                            .add_sized(
                                [36., 32.],
                                Button::new(RichText::new("-").size(24.).strong().color(pal!(ink)))
                                    .fill(pal!(soft))
                                    .corner_radius(8),
                            )
                            .on_hover_text("Close");
                        if close.clicked() {
                            close_clicked = true;
                        }
                    });
                });
                ui.add_space(2.);
                ui.label("1. Paste a playlist link from your current music service.");
                ui.label("2. Choose the service you're moving to.");
                ui.label("3. Every song is re-found on that service and saved as ready-to-import playlist files.");
                ui.add_space(10.);
                ui.horizontal(|ui| {
                    let bw = 138.;
                    let w = (ui.available_width() - bw - 78. - 2. * ui.spacing().item_spacing.x).max(200.);
                    let te = ui.add_sized(
                        [w, 36.],
                        TextEdit::singleline(&mut dlg.link)
                            .hint_text("https://open.spotify.com/playlist/...")
                            .margin(Margin::symmetric(10, 8)),
                    );
                    if !dlg.focused_once {
                        te.request_focus();
                        dlg.focused_once = true;
                    }
                    if te.changed() {
                        dlg.status = None;
                    }
                    let enter = te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if action_btn(ui, "Paste", 78., false, true) {
                        paste = true;
                    }
                    if action_btn(ui, "Transfer songs", 150., true, !running) || enter {
                        go = true;
                    }
                    if action_btn(ui, "Open in browser", bw, false, true) {
                        if let Ok(url) = normalize_playlist_link(&dlg.link) {
                            ctx.open_url(OpenUrl::new_tab(url));
                        }
                    }
                });
                ui.add_space(9.);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Move to").size(13.).color(pal!(ink)));
                    ComboBox::from_id_salt("transfer-target")
                        .width(180.)
                        .show_index(
                            ui,
                            &mut dlg.target,
                            web::TRANSFER_TARGETS.len(),
                            |i| web::TRANSFER_TARGETS[i].1,
                        );
                    ui.label(
                        RichText::new("More services get matching support over time.")
                            .size(12.)
                            .color(pal!(gray)),
                    );
                });
                ui.add_space(9.);
                Frame::new()
                    .fill(pal!(warn_bg))
                    .stroke(Stroke::new(1_f32, pal!(warn_line)))
                    .corner_radius(8)
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(
                                "Soundloop reads the track list from the link, finds each song on the service you're moving to, and saves transfer.m3u (opens straight in Apple Music, VLC and most players) plus transfer.csv with every matched link, in your output folder. Every song in the source list is accounted for: any that couldn't be found go into not-found.m3u with a search link, so none are lost. Creating the playlist inside another streaming account needs that service's own sign-in, so the ready-to-import files are the transfer.",
                            )
                            .size(13.)
                            .color(pal!(warn_ink)),
                        );
                    });
                if let Some(st) = state {
                    ui.add_space(9.);
                    let (bg, fg) = match (st.ok, st.running) {
                        (_, true) => (
                            pal!(pale),
                            Color32::from_rgb(43, 106, 220),
                        ),
                        (Some(true), false) => (
                            pal!(good_bg),
                            pal!(good_ink),
                        ),
                        _ => (
                            pal!(bad_bg),
                            pal!(bad_ink),
                        ),
                    };
                    Frame::new()
                        .fill(bg)
                        .corner_radius(7)
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(&st.text).size(13.).color(fg));
                        });
                }
                if let Some((ok, msg)) = &dlg.status {
                    ui.add_space(9.);
                    let (bg, fg) = if *ok {
                        (
                            pal!(good_bg),
                            pal!(good_ink),
                        )
                    } else {
                        (
                            pal!(bad_bg),
                            pal!(bad_ink),
                        )
                    };
                    Frame::new()
                        .fill(bg)
                        .corner_radius(7)
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(msg).size(13.).color(fg));
                        });
                }
            });
        if paste {
            match arboard::Clipboard::new().and_then(|mut cb| cb.get_text()) {
                Ok(text) if !text.trim().is_empty() => {
                    dlg.link = text.trim().to_owned();
                    dlg.status = None;
                }
                _ => {
                    dlg.status = Some((
                        false,
                        "Couldn't read a link. Copy the playlist URL and try Paste again.".into(),
                    ))
                }
            }
        }
        if go {
            match normalize_playlist_link(&dlg.link) {
                Ok(url) => next = TransferAction::Go(url),
                Err(err) => dlg.status = Some((false, err)),
            }
        }
        if close_clicked || modal.should_close() {
            TransferAction::Close
        } else {
            next
        }
    }

    enum DeviceMsg {
        Status(String),
        Done(Result<device::Sent, String>),
    }
    struct DeviceDialog {
        devices: Vec<device::Device>,
        sel: usize,
        previews: bool,
        status: Option<(bool, String)>,
        busy: bool,
        /// A folder the person picked by hand, kept across refreshes.
        manual: Option<PathBuf>,
    }
    impl Default for DeviceDialog {
        fn default() -> Self {
            DeviceDialog {
                devices: device::scan(),
                sel: 0,
                previews: false,
                status: None,
                busy: false,
                manual: None,
            }
        }
    }
    impl DeviceDialog {
        fn refresh(&mut self) {
            let keep = self.manual.clone().filter(|p| p.is_dir());
            self.devices = device::scan();
            if let Some(path) = keep {
                self.devices.retain(|d| d.root != path);
                self.devices.insert(0, device::manual(&path));
            }
            self.sel = 0;
        }
    }
    enum DeviceAction {
        None,
        Close,
        ChooseFolder,
        Send,
    }
    fn show_device_dialog(
        ctx: &Context,
        dlg: &mut DeviceDialog,
        count: usize,
        bytes: u64,
        previews: usize,
    ) -> DeviceAction {
        let mut next = DeviceAction::None;
        let mut close = false;
        let mut send = false;
        let mut choose = false;
        let mut refresh = false;
        let mut eject = false;
        if dlg.sel >= dlg.devices.len() {
            dlg.sel = 0;
        }
        let selected = dlg.devices.get(dlg.sel);
        let modal = Modal::new(Id::new("soundloom-device-dialog"))
            .backdrop_color(Color32::from_black_alpha(150))
            .frame(
                Frame::new()
                    .fill(pal!(paper))
                    .inner_margin(22)
                    .corner_radius(14)
                    .stroke(Stroke::new(1_f32, pal!(border))),
            )
            .show(ctx, |ui| {
                ui.set_width(600.);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Send to a music player")
                            .size(23.)
                            .strong()
                            .color(pal!(ink)),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_sized(
                                [36., 32.],
                                Button::new(RichText::new("-").size(24.).strong().color(pal!(ink)))
                                    .fill(pal!(soft))
                                    .corner_radius(8),
                            )
                            .on_hover_text("Close")
                            .clicked()
                        {
                            close = true;
                        }
                    });
                });
                ui.add_space(2.);
                ui.label("Plug in your iPod, MP3 player or memory card, then pick it below.");
                ui.label("Songs are copied with their title, artist, album and cover art in place.");
                ui.add_space(10.);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Connected players").size(13.).strong().color(pal!(ink)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if small_link(ui, "Refresh") {
                            refresh = true;
                        }
                    });
                });
                ui.add_space(2.);
                Frame::new()
                    .fill(pal!(well))
                    .stroke(Stroke::new(1_f32, pal!(border)))
                    .corner_radius(8)
                    .inner_margin(Margin::symmetric(6, 6))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ScrollArea::vertical()
                            .id_salt("device-list")
                            .max_height(148.)
                            .show(ui, |ui| {
                                if dlg.devices.is_empty() {
                                    ui.add_space(14.);
                                    ui.vertical_centered(|ui| {
                                        ui.label(
                                            RichText::new("No player found")
                                                .size(14.)
                                                .strong()
                                                .color(pal!(ink)),
                                        );
                                        ui.label(
                                            RichText::new(
                                                "Connect it, give it a moment, then click Refresh. You can also choose a folder.",
                                            )
                                            .size(12.5)
                                            .color(pal!(gray)),
                                        );
                                    });
                                    ui.add_space(14.);
                                }
                                for (i, d) in dlg.devices.iter().enumerate() {
                                    let (r, resp) = ui.allocate_exact_size(
                                        vec2(ui.available_width(), 40.),
                                        Sense::click(),
                                    );
                                    if i == dlg.sel {
                                        ui.painter().rect_filled(r, 6, pal!(select));
                                    } else if resp.hovered() {
                                        ui.painter().rect_filled(r, 6, pal!(soft));
                                    }
                                    let dot = r.left_center() + vec2(15., 0.);
                                    ui.painter().circle_stroke(dot, 7., Stroke::new(1.4_f32, pal!(gray)));
                                    if i == dlg.sel {
                                        ui.painter().circle_filled(dot, 4., pal!(accent));
                                    }
                                    ui.painter().text(
                                        r.left_center() + vec2(30., -8.),
                                        Align2::LEFT_CENTER,
                                        short_name(&d.name, 38),
                                        FontId::proportional(13.5),
                                        pal!(ink),
                                    );
                                    ui.painter().text(
                                        r.left_center() + vec2(30., 9.),
                                        Align2::LEFT_CENTER,
                                        format!(
                                            "{}  ·  {} free",
                                            d.kind.label(),
                                            format_size(d.free)
                                        ),
                                        FontId::proportional(11.5),
                                        pal!(gray),
                                    );
                                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                        dlg.sel = i;
                                    }
                                }
                            });
                    });
                ui.add_space(4.);
                ui.horizontal(|ui| {
                    if small_link(ui, "Choose a folder instead…") {
                        choose = true;
                    }
                    if selected.is_some() {
                        ui.label(
                            RichText::new(format!(
                                "Destination: {}",
                                short_path(&selected.unwrap().root.to_string_lossy(), 52)
                            ))
                            .size(11.5)
                            .color(pal!(gray)),
                        );
                    }
                });
                ui.add_space(8.);
                Frame::new()
                    .fill(pal!(warn_bg))
                    .stroke(Stroke::new(1_f32, pal!(warn_line)))
                    .corner_radius(8)
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(
                                "An iPod keeps songs in its hidden music folder, so Soundloop puts them there. Newer iPods show them after one normal sync in Apple Devices, Finder or iTunes; older players and memory cards play the files straight away. A Soundloop playlist is written alongside, and nothing already on the player is overwritten.",
                            )
                            .size(12.5)
                            .color(pal!(warn_ink)),
                        );
                    });
                ui.add_space(9.);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{count} converted song{}  ·  {}",
                            if count == 1 { "" } else { "s" },
                            format_size(bytes)
                        ))
                        .size(13.)
                        .color(pal!(ink)),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if previews > 0 {
                            ui.checkbox(
                                &mut dlg.previews,
                                RichText::new("Include previews").size(12.5),
                            );
                        }
                    });
                });
                if let Some(d) = selected {
                    if d.free > 0 && bytes + 4 * 1024 * 1024 > d.free {
                        ui.add_space(4.);
                        ui.label(
                            RichText::new("The player is short of room for this many songs - untick previews or send fewer.")
                                .size(12.5)
                                .color(pal!(bad)),
                        );
                    }
                }
                if let Some((ok, msg)) = &dlg.status {
                    ui.add_space(9.);
                    let (bg, fg) = if *ok {
                        (
                            pal!(good_bg),
                            pal!(good_ink),
                        )
                    } else {
                        (
                            pal!(bad_bg),
                            pal!(bad_ink),
                        )
                    };
                    Frame::new()
                        .fill(bg)
                        .corner_radius(7)
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(msg).size(13.).color(fg));
                        });
                }
                ui.add_space(11.);
                ui.horizontal(|ui| {
                    let can = count > 0 && !dlg.busy && selected.is_some();
                    if ui
                        .add_enabled(
                            can,
                            Button::new(
                                RichText::new(if dlg.busy {
                                    "Sending…".to_string()
                                } else if count == 1 {
                                    "Send 1 song".to_string()
                                } else {
                                    format!("Send {count} songs")
                                })
                                .size(14.5)
                                .strong()
                                .color(pal!(on_accent)),
                            )
                            .fill(if can {
                                pal!(accent)
                            } else {
                                Color32::from_rgb(190, 200, 216)
                            })
                            .corner_radius(7)
                            .min_size(vec2(170., 38.)),
                        )
                        .clicked()
                    {
                        send = true;
                    }
                    if selected.is_some_and(|d| d.removable) {
                        if ui
                            .add_enabled(
                                !dlg.busy,
                                Button::new(RichText::new("Eject safely").size(13.).color(pal!(ink)))
                                    .fill(pal!(soft))
                                    .corner_radius(7)
                                    .min_size(vec2(110., 38.)),
                            )
                            .clicked()
                        {
                            eject = true;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_sized(
                                [96., 38.],
                                Button::new(RichText::new("Close").size(14.).color(pal!(ink)))
                                    .fill(pal!(soft))
                                    .corner_radius(7),
                            )
                            .clicked()
                        {
                            close = true;
                        }
                    });
                });
            });
        if refresh {
            dlg.refresh();
            dlg.status = None;
        }
        if choose {
            next = DeviceAction::ChooseFolder;
        }
        if send && !dlg.busy {
            next = DeviceAction::Send;
        }
        if eject {
            if let Some(d) = dlg.devices.get(dlg.sel) {
                device::eject(&d.root);
                dlg.status = Some((
                    true,
                    format!("{} is being handed over - wait for the light to stop before unplugging.", d.name),
                ));
            }
        }
        if close || modal.should_close() {
            DeviceAction::Close
        } else {
            next
        }
    }

    fn show_key_dialog(
        c: &Context,
        dialog: &mut KeyDialog,
        locked: &[(String, String)],
        saved_keys: usize,
    ) -> KeyAction {
        let mut action = KeyAction::None;
        let modal = Modal::new(Id::new("decryption-keys"))
            .backdrop_color(Color32::from_black_alpha(120))
            .frame(
                Frame::new()
                    .fill(pal!(paper))
                    .inner_margin(22)
                    .corner_radius(12)
                    .stroke(Stroke::new(1_f32, pal!(border))),
            )
            .show(c, |ui| {
                ui.set_width(520.);
                ui.label(RichText::new("Decryption keys").size(21.).strong().color(pal!(ink)));
                ui.add_space(4.);
                ui.label(
                    RichText::new(
                        "Services lock their songs with copy protection. A song stays Locked until its key is known: paste the key ID, a space, then the key - both 32 characters. Keys are saved on this PC only and unlock the songs the next time you convert. Apple FairPlay files (.m4p) are the exception: that older protection needs the song's service link instead.",
                    )
                    .size(12.5)
                    .color(pal!(gray)),
                );
                ui.add_space(10.);
                ui.label(
                    RichText::new(format!("{saved_keys} key{} saved on this PC.", if saved_keys == 1 { "" } else { "s" }))
                        .size(11.5)
                        .color(pal!(gray)),
                );
                if locked.is_empty() {
                    ui.label(
                        RichText::new("No locked songs in the queue right now.")
                            .size(12.5)
                            .color(pal!(gray)),
                    );
                } else {
                    ui.label(RichText::new("Songs waiting for a key").size(12.).strong().color(pal!(ink)));
                    for (name, kid) in locked.iter().take(6) {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(short_name(name, 34)).size(12.).color(pal!(ink)));
                            ui.label(RichText::new(kid.clone()).size(11.5).color(pal!(gray)));
                            if small_link(ui, "Copy key ID") {
                                ui.ctx().copy_text(kid.clone());
                            }
                        });
                    }
                    if locked.len() > 6 {
                        ui.label(
                            RichText::new(format!("?and {} more.", locked.len() - 6))
                                .size(11.5)
                                .color(pal!(gray)),
                        );
                    }
                }
                ui.add_space(10.);
                ScrollArea::vertical().max_height(150.).show(ui, |ui| {
                    ui.add_sized(
                        [ui.available_width(), 146.],
                        TextEdit::multiline(&mut dialog.text)
                            .hint_text("e.g.  11223344556677889900aabbccddeeff  00112233445566778899aabbccddeeff")
                            .margin(Margin::symmetric(8, 6)),
                    );
                });
                if let Some(err) = &dialog.error {
                    ui.add_space(4.);
                    ui.label(RichText::new(err).size(12.).color(pal!(bad)));
                }
                if dialog.saved {
                    ui.add_space(4.);
                    ui.label(
                        RichText::new("Saved. Locked songs unlock when you convert them.")
                            .size(12.)
                            .color(pal!(good)),
                    );
                }
                ui.add_space(12.);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_sized(
                            [106., 34.],
                            Button::new(RichText::new("Close").size(14.).strong().color(pal!(ink)))
                                .corner_radius(7),
                        )
                        .clicked()
                    {
                        action = KeyAction::Close;
                    }
                    if ui
                        .add_sized(
                            [118., 34.],
                            Button::new(
                                RichText::new("Save keys")
                                    .size(14.)
                                    .strong()
                                    .color(pal!(on_accent)),
                            )
                            .fill(pal!(accent))
                            .corner_radius(7),
                        )
                        .clicked()
                    {
                        action = KeyAction::Save;
                    }
                });
            });
        if modal.should_close() {
            action = KeyAction::Close;
        }
        action
    }

    fn tiny_btn(ui: &mut Ui, label: &str, width: f32, enabled: bool) -> bool {
        let text_col = if enabled {
            pal!(ink)
        } else {
            Color32::from_rgb(160, 168, 182)
        };
        let fill = if enabled {
            pal!(soft)
        } else {
            Color32::from_rgb(244, 246, 249)
        };
        ui.add_enabled(
            enabled,
            Button::new(RichText::new(label).size(14.).strong().color(text_col))
                .fill(fill)
                .corner_radius(7)
                .min_size(vec2(width, 32.)),
        )
        .clicked()
    }
    fn action_btn(ui: &mut Ui, label: &str, width: f32, primary: bool, enabled: bool) -> bool {
        let text_col = if !enabled {
            Color32::from_rgb(160, 168, 182)
        } else if primary {
            pal!(paper)
        } else {
            pal!(ink)
        };
        let fill = if !enabled {
            Color32::from_rgb(244, 246, 249)
        } else if primary {
            pal!(accent)
        } else {
            pal!(soft)
        };
        ui.add_enabled(
            enabled,
            Button::new(RichText::new(label).size(14.5).strong().color(text_col))
                .fill(fill)
                .corner_radius(8)
                .min_size(vec2(width, 36.)),
        )
        .clicked()
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum NoticeKind {
        Good,
        Info,
        Bad,
    }
    struct Notice {
        kind: NoticeKind,
        text: String,
        /// Offer a one-click retry for songs that failed.
        retry: bool,
    }
    #[derive(Clone)]
    struct ImportState {
        running: bool,
        ok: Option<bool>,
        text: String,
        /// A single song rather than a playlist; the result keeps one song.
        single: bool,
    }
    struct Track {
        path: PathBuf,
        result: Option<Result<PathBuf, String>>,
        include: bool,
        web: Option<web::WebTrack>,
        phase: Option<String>,
        /// Name of the playlist subfolder this song belongs to, if any.
        dest: Option<String>,
        /// Saved as a short official preview because no full copy answered.
        preview: bool,
        /// Why the last locate attempt for this song came up short.
        locate_note: Option<String>,
        /// Copy protection found in the file itself, if any.
        lock: Option<drm::Lock>,
        /// How far this song's save has got, from 0 to 1, for its progress bar.
        progress: f32,
    }
    /// One piece of work for the converter worker. Jobs are queued in order, so a
    /// song added while a playlist converts simply takes its turn after the rest.
    enum JobItem {
        Local(usize, PathBuf, PathBuf),
        Web(usize, web::WebTrack, PathBuf),
    }
    impl Track {
        fn display_name(&self) -> String {
            if let Some(w) = &self.web {
                w.display()
            } else {
                self.path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| self.path.display().to_string())
            }
        }
        fn kind(&self) -> String {
            if self.path.as_os_str().is_empty() {
                if let Some(w) = &self.web {
                    return w.service.to_uppercase();
                }
                return "AUDIO".to_string();
            }
            self.path
                .extension()
                .map(|e| e.to_string_lossy().to_uppercase())
                .unwrap_or_else(|| "AUDIO".to_string())
        }
        fn size(&self) -> String {
            if self.path.as_os_str().is_empty() {
                if let Some(w) = &self.web {
                    if w.duration > 0 {
                        return format!("{}:{:02}", w.duration / 60, w.duration % 60);
                    }
                }
                return String::new();
            }
            fs::metadata(&self.path)
                .map(|m| format_size(m.len()))
                .unwrap_or_default()
        }
    }
    #[derive(Default)]
    struct Studio {
        startup_check: bool,
        shot: Option<String>,
        frame: u32,
        files: Vec<Track>,
        folder: PathBuf,
        fmt: usize,
        quality: usize,
        rx: Option<Receiver<web::Job>>,
        /// The workers' job intakes, kept open for the whole run so an extra song
        /// can join a playlist that is still converting. Two or three songs convert
        /// side by side instead of one after another.
        jobs: Vec<Sender<JobItem>>,
        /// Which worker gets the next job, so the load is spread.
        next_job: usize,
        /// Jobs sent and not finished yet; the run closes when it reaches zero.
        pending: usize,
        /// The playlist the next imported song should join, while the
        /// "Add another song" window is open.
        add_target: Option<String>,
        import_rx: Option<Receiver<web::ImportMsg>>,
        import_state: Option<ImportState>,
        transfer_rx: Option<Receiver<web::TransferMsg>>,
        transfer_state: Option<ImportState>,
        transfer_dialog: Option<TransferDialog>,
        locate_rx: Option<Receiver<web::LocateMsg>>,
        /// Songs the locator found and songs it couldn't, for the closing notice.
        locate_batch: (usize, usize),
        history: Vec<PathBuf>,
        past: bool,
        /// The Failed songs screen, while it is open.
        failures: bool,
        /// Songs that failed and songs already converted, kept between runs.
        memory: memory::Memory,
        /// When the saved-files check last ran, so a deleted song soon shows as
        /// convertible again without the person doing anything.
        pruned_at: u64,
        query: String,
        current: Option<usize>,
        /// The song saving right now, shown by name in the top box.
        converting: Option<usize>,
        /// The row to bring into view once, when the saving moves on.

        /// The logo picture, ready to draw.
        logo: Option<TextureHandle>,
        about: bool,
        /// The "How a song is converted" window, while it is open.
        how: bool,
        picker: Option<Picker>,
        playlist_dialog: Option<PlaylistDialog>,
        /// The Import a song window, while it is open.
        song_dialog: Option<SongDialog>,
        mixes: Vec<(String,String)>,
        notice: Option<Notice>,
        last_dir: PathBuf,
        services: BTreeSet<&'static str>,
        services_open: bool,
        /// Whether the output settings are unfolded (they fold away by default
        /// once the person folds them, so the song list keeps the room).
        output_open: bool,
        services_draft: Option<BTreeSet<&'static str>>,
        /// Songs saved and failed in the current run, for the closing notice.
        batch: (usize, usize, usize),
        /// Whether every playlist is saved in its own subfolder inside the output
        /// folder. Turned off, all songs land in the output folder itself.
        playlist_folders: bool,
        /// The dark look. Kept between runs.
        dark: bool,
        /// Settings is showing instead of the queue.
        settings: bool,
        /// The sidebar order, changeable in Settings and by dragging.
        side: Vec<SideItem>,
        /// The sidebar row being dragged, by position in `side`.
        side_from: Option<usize>,
    /// Where the mouse went down on that row, so a click is told from a drag.
    side_press: Option<Pos2>,
        /// The Check for updates window.
        updates: Option<UpdateDialog>,
        /// Where updates are looked for, kept in step with the field.
        updates_from: String,
        /// The update look running in the background.
        update_rx: Option<Receiver<(bool, String)>>,
        /// Look for updates on its own when the program starts.
        updates_check: bool,
        /// A look is running, so the check waits.
        updates_checking: bool,
        /// The running look is the quiet one, so it answers with a notice.
        looking_silent: bool,
        /// A later version was found and has not been dealt with; the bar above
        /// the queue offers it.
        update_found: Option<update::Manifest>,
        /// What to hand to the setup program once the download lands.
        update_want: Option<(PathBuf, String)>,
        /// Set when the download has landed: the window closes so the file can
        /// be replaced.
        update_swap: Option<(PathBuf, String)>,
        /// Decryption keys saved on this PC, keyed by song key id.
        keys: drm::Keys,
        /// The Decryption keys window, while it is open.
        key_dialog: Option<KeyDialog>,
        /// The Send to a music player window, while it is open.
        device_dialog: Option<DeviceDialog>,
        device_rx: Option<Receiver<DeviceMsg>>,
        /// The next folder picked is a player rather than the output folder.
        device_pick: bool,
    }

    #[derive(Default)]
    struct KeyDialog {
        text: String,
        error: Option<String>,
        saved: bool,
    }

    enum KeyAction {
        None,
        Close,
        Save,
    }
    fn open(p: &PathBuf) {
        reveal(p);
    }
    impl Studio {
        fn add(&mut self, mut paths: Vec<PathBuf>) {
            paths.sort_by_key(|p| is_playlist(p));
            self.past = false;
            self.failures = false;
            let mut added_audio = false;
            let mut handled_playlist = false;
            let mut skipped_items = 0usize;
            let mut added_locked = 0usize;
            let mut added_fairplay = 0usize;
            for p in paths {
                if is_playlist(&p) {
                    handled_playlist = true;
                    self.import_playlist(p);
                } else if p.is_file() {
                    if is_audio(&p) {
                        if !self.files.iter().any(|a| a.path == p) {
                            let lock = drm::inspect(&p);
                            match &lock {
                                Some(l) if l.fairplay() => added_fairplay += 1,
                                Some(_) => added_locked += 1,
                                None => {}
                            }
                            self.files.push(Track {
                                path: p,
                                result: None,
                                include: true,
                                web: None,
                                phase: None,
                            preview: false, locate_note: None, lock, dest: None,
                            progress: 0.0,
                            });
                            added_audio = true;
                        }
                    } else {
                        skipped_items += 1;
                    }
                }
            }
            if !handled_playlist {
                if added_fairplay > 0 && added_locked == 0 {
                    self.notice = Some(Notice {
                        kind: NoticeKind::Info,
                        text: format!(
                            "Added {added_fairplay} Apple FairPlay {}. That old protection can't be unwrapped - import the same {} by service link instead.",
                            if added_fairplay == 1 { "file" } else { "files" },
                            if added_fairplay == 1 { "song" } else { "songs" }
                        ),
                        retry: false,
                    });
                } else if added_locked > 0 {
                    self.notice = Some(Notice {
                        kind: NoticeKind::Info,
                        text: format!(
                            "Added {added_locked} copy-protected {}. Paste the key under File - Decryption keys to unlock {}.",
                            if added_locked == 1 { "song" } else { "songs" },
                            if added_locked == 1 { "it" } else { "them" }
                        ),
                        retry: false,
                    });
                } else if skipped_items > 0 {
                    let msg = format!(
                        "Skipped {skipped_items} item{} that {} not supported audio.",
                        if skipped_items == 1 { "" } else { "s" },
                        if skipped_items == 1 { "is" } else { "are" }
                    );
                    self.notice = Some(Notice {

                        kind: NoticeKind::Info,
                        text: msg,
                        retry: false,
                    });
                } else if added_audio {
                    self.notice = None;
                }
            }
            if self.current.is_none() && !self.files.is_empty() {
                self.current = Some(0);
            }
        }
        fn import_playlist(&mut self, path: PathBuf) {
            if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) {
                match exports::spotify(&path) {
                    Ok(lists)=> self.mixes=lists,
                    Err(text)=> self.notice=Some(Notice{kind:NoticeKind::Bad,text,retry:false}),
                }
                return;
            }
            self.past = false;
            self.failures = false;
            if matches!(path.extension().unwrap_or_default().to_string_lossy().to_lowercase().as_str(),"csv"|"tsv"|"txt") {
                let result = exports::select(&path, &mut self.files);
                if result.is_ok() {
                    let folder = path
                        .file_stem()
                        .map(|n| web::sanitize(&n.to_string_lossy()))
                        .unwrap_or_default();
                    for t in self.files.iter_mut().filter(|t| t.include) {
                        t.dest = Some(folder.clone());
                    }
                }
                self.notice = Some(Notice {
                    kind: if result.is_ok() { NoticeKind::Good } else { NoticeKind::Bad },
    text: result.unwrap_or_else(|e| e),
                    retry: false,
                });
                self.query.clear();
                self.current = self.files.iter().position(|t| t.include);
                return;
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "playlist".to_string());
            let folder = path
                .file_stem()
                .map(|n| web::sanitize(&n.to_string_lossy()))
                .unwrap_or_default();
            match read_playlist(&path) {
                Ok(pl) => {
                    let before = self.files.len();
                    let mut already = 0usize;
                    for track in pl.tracks {
                        if self.files.iter().any(|a| a.path == track) {
                            already += 1;
                        } else {
                            let lock = drm::inspect(&track);
                            self.files.push(Track {
                                path: track,
                                result: None,
                                include: true,
                                web: None,
                                phase: None,
                            preview: false, locate_note: None, lock,
                            dest: Some(folder.clone()),
                            progress: 0.0,
                            });
                        }
                    }
                    let added = self.files.len() - before;
                    let mut msg = if added > 0 {
                        format!(
                            "Added {added} {} from {name}.",
                            if added == 1 { "track" } else { "tracks" }
                        )
                    } else if already > 0 {
                        format!("Every local track in {name} is already in the queue.")
                    } else {
                        format!("No local audio tracks were found in {name}.")
                    };
                    let mut skipped = Vec::new();
                    if pl.missing > 0 {
                        skipped.push(format!("{} missing", pl.missing));
                    }
                    if pl.streams > 0 {
                        skipped.push(format!(
                            "{} web stream{} not downloaded",
                            pl.streams,
                            if pl.streams == 1 { "" } else { "s" }
                        ));
                    }
                    if pl.skipped > 0 {
                        skipped.push(format!("{} non-audio or unreadable", pl.skipped));
                    }
                    if already > 0 {
                        skipped.push(format!("{already} already queued"));
                    }
                    if !skipped.is_empty() {
                        msg.push_str(&format!(" Skipped: {}.", skipped.join(", ")));
                    }
                    self.notice = Some(Notice {
                        kind: if added > 0 {
                            NoticeKind::Good
                        } else {
                            NoticeKind::Info
                        },
                        text: msg,
                        retry: false,
                    });
                }
                Err(err) => {
                    self.notice = Some(Notice {

                        kind: NoticeKind::Bad,
                        text: err,
                        retry: false,
                    });
                }
            }
            if self.current.is_none() && !self.files.is_empty() {
                self.current = Some(0);
            }
        }
        fn start_import(&mut self, text: String, single: bool, video: bool) {
            let (tx, rx) = channel::<web::ImportMsg>();
            self.import_rx = Some(rx);
            self.import_state = Some(ImportState {
                running: true,
                ok: None,
                text: if single {
                    "Finding the song\u{2026}".into()
                } else {
                    "Contacting the service\u{2026}".into()
                },
                single,
            });
            std::thread::spawn(move || {
                if single {
                    let res = web::find_one(&text).map(|mut t| {
                        t.video = video;
                        (t.display(), vec![t])
                    });
                    let _ = tx.send(web::ImportMsg::Done(res));
                    return;
                }
                let _ = tx.send(web::ImportMsg::Status("Reading the track list\u{2026}".into()));
                match web::fetch_import(&text) {
                    Ok(res) => {
                        let _ = tx.send(web::ImportMsg::Done(Ok(res)));
                    }
                    Err(e) => {
                        let _ = tx.send(web::ImportMsg::Done(Err(e)));
                    }
                }
            });
        }
        fn start_transfer(&mut self, url: String, target: usize) {
            let (target_id, target_label) = web::TRANSFER_TARGETS[target];
            let (tx, rx) = channel::<web::TransferMsg>();
            self.transfer_rx = Some(rx);
            self.transfer_state = Some(ImportState {
                running: true,
                ok: None,
                text: "Contacting the service\u{2026}".into(),
                single: false,
            });
            let dir = self.folder.clone();
            let skip: Vec<String> = self.memory.done.iter().map(|d| d.key.clone()).collect();
            std::thread::spawn(move || {
                let res = web::run_transfer(&url, target_id, target_label, &dir, &skip, &|s| {
                    let _ = tx.send(web::TransferMsg::Status(s.to_string()));
                });
                let _ = tx.send(web::TransferMsg::Done(res));
            });
        }
        /// Copies finished songs to a connected player on a worker thread.
        fn start_send(&mut self, files: Vec<PathBuf>, root: PathBuf, kind: device::Kind, name: String) {
            let (tx, rx) = channel::<DeviceMsg>();
            self.device_rx = Some(rx);
            if let Some(d) = self.device_dialog.as_mut() {
                d.busy = true;
                d.status = Some((true, format!("Sending to {name}\u{2026}")));
            }
            std::thread::spawn(move || {
                let keep = &tx;
                let res = device::send(&root, kind, &files, &|s| {
                    let _ = keep.send(DeviceMsg::Status(s));
                });
                let _ = tx.send(DeviceMsg::Done(res));
            });
        }
        /// Opens the Import a song window, dropping an old finished status.
        fn open_song(&mut self) {
            self.open_import_tab(ImportTab::Song);
        }
        /// Opens the import window already on the video tab, from a YouTube link
        /// being pasted straight into it.
        fn open_video(&mut self) {
            self.open_import_tab(ImportTab::Video);
        }
        /// Opens Check for updates, looking straight away when a place is set.
        fn open_updates(&mut self) {
            self.updates = Some(UpdateDialog::default());
            // A blank field means the release repository, so there is
            // always somewhere to look.
            self.look_for_update();
        }

        /// Starts putting a found update in place. Soundloop closes itself, since a
        /// running program cannot replace its own file.
        fn start_update(&mut self) {
            let Some(dlg) = self.updates.as_mut() else { return };
            let Some(m) = dlg.found.clone() else { return };
            dlg.swapping = true;
            let base = update::place(&self.updates_from).to_string();
            let setup = update::installed_setup();
            let (tx, rx) = channel::<(bool, String)>() ;
            self.update_rx = Some(rx);
            self.update_want = Some((setup, base.clone()));
            std::thread::spawn(move || {
                let out = match update::stage(&base, &m).and_then(|p| {
                    update::check_public(&p, &m).map(|_| p)
                }) {
                    Ok(_) => (true, String::new()),
                    Err(e) => (false, e),
                };
                let _ = tx.send(out);
            });
        }

        /// Looks for an update without opening a window, for the Settings button
    /// and the automatic look at startup.
    fn check_in_background(&mut self) {
        if self.updates_checking {
            return;
        }
        let base = update::place(&self.updates_from).to_string();
        self.updates_checking = true;
        let (tx, rx) = channel::<(bool, String)>();
        self.update_rx = Some(rx);
        std::thread::spawn(move || {
            let out = match update::fetch_manifest(&base) {
                Ok(m) => (true, serde_json::to_string(&serde_json::json!({
                    "version": m.version, "file": m.file, "notes": m.notes,
                })).unwrap_or_default()),
                Err(e) => (false, e),
            };
            let _ = tx.send(out);
        });
        self.looking_silent = true;
    }

    /// Asks the update place what version it holds.
        fn look_for_update(&mut self) {
            let base = update::place(&self.updates_from).to_string();
            let Some(dlg) = self.updates.as_mut() else {
                return;
            };
            if dlg.looking {
                return;
            }
            dlg.looking = true;
            dlg.status = None;
            dlg.found = None;
            let (tx, rx) = channel::<(bool, String)>() ;
            self.update_rx = Some(rx);
            std::thread::spawn(move || {
                let res = update::fetch_manifest(&base);
                let _ = tx.send(match res {
                    Ok(m) => (true, serde_json::to_string(&serde_json::json!({
                        "version": m.version, "file": m.file, "notes": m.notes,
                    })).unwrap_or_default()),
                    Err(e) => (false, e),
                });
            });
        }

        fn open_import_tab(&mut self, tab: ImportTab) {
            if self.import_state.as_ref().is_some_and(|s| !s.running) {
                self.import_state = None;
            }
            self.add_target = None;
            self.song_dialog = Some(SongDialog {
                tab,
                ..Default::default()
            });
        }
        /// Opens the same window to add one more song to a playlist that is
        /// converting, so the song joins its subfolder.
        fn open_add_song(&mut self, playlist: Option<String>) {
            self.open_song();
            self.add_target = playlist;
        }
        fn open_picker(&mut self, mode: PickMode) {        let start = match mode {
                PickMode::Files | PickMode::Playlist => {
                    if self.last_dir.is_dir() {
                        self.last_dir.clone()
                    } else {
                        default_music_dir()
                    }
                }
                PickMode::Folder => self.folder.clone(),
            };
            self.picker = Some(Picker::new(mode, start));
        }
        /// Sets the song order up and hands it to the worker, which keeps taking
        /// jobs while the playlist converts.
        fn run(&mut self) {
            self.batch = (0, 0, 0);
            self.converting = None;
            let separate = self.playlist_folders;
            let root = self.folder.clone();
            let mut jobs_local: Vec<(usize, PathBuf, PathBuf)> = Vec::new();
            let mut jobs_web: Vec<(usize, web::WebTrack, PathBuf)> = Vec::new();
            for (i, t) in self.files.iter_mut().enumerate() {
                if !t.include || matches!(t.result, Some(Ok(_))) {
                    continue;
                }
                t.result = None;
                t.phase = None;
                t.progress = 0.0;
                let dir = save_dir(&root, t.dest.as_deref(), separate);
                if let Some(w) = t.web.clone() {
                    jobs_web.push((i, w, dir));
                } else {
                    jobs_local.push((i, t.path.clone(), dir));
                }
            }
            self.start_worker();
            for (i, p, dir) in jobs_local {
                self.push_job(JobItem::Local(i, p, dir));
            }
            for (i, w, dir) in jobs_web {
                self.push_job(JobItem::Web(i, w, dir));
            }
        }
        /// Starts the converter workers for this run, unless they already run.
        fn start_worker(&mut self) {
            if !self.jobs.is_empty() {
                return;
            }
            let (done, rx) = channel::<web::Job>();
            self.rx = Some(rx);
            let (f, q) = (self.fmt, ["128k", "192k", "256k", "320k"][self.quality]);
            let keys = self.keys.clone();
            for _ in 0..3 {
                let (tx, jobs) = channel::<JobItem>();
                self.jobs.push(tx);
                let done = done.clone();
                let keys = keys.clone();
                std::thread::spawn(move || {
                    while let Ok(job) = jobs.recv() {
                        match job {
                            JobItem::Local(i, p, dir) => {
                                let keep = &done;
                                let _ = keep.send(web::Job::Start(i));
                                let secs = web::audio_seconds(&p);
                                let res = convert_unlocked_progress(&p, dir, f, q, &keys, secs, &|pct| {
                                    let _ = keep.send(web::Job::Percent(i, pct));
                                })
                                .map(|path| web::Saved { path, preview: false });
                                if done.send(web::Job::Done(i, res)).is_err() {
                                    return;
                                }
                            }
                            JobItem::Web(i, w, dir) => {
                                let keep = &done;
                                let _ = keep.send(web::Job::Start(i));
                                let res = web::fetch_and_convert(&w, &dir, f, q, &|s| {
                                    let _ = keep.send(web::Job::Phase(i, s.to_string()));
                                });
                                if done.send(web::Job::Done(i, res)).is_err() {
                                    return;
                                }
                            }
                        }
                    }
                });
            }
        }
        /// Hands one worker another song and keeps the run open for it.
        fn push_job(&mut self, job: JobItem) {
            self.start_worker();
            if self.jobs.is_empty() {
                return;
            }
            let which = self.next_job % self.jobs.len();
            self.next_job = self.next_job.wrapping_add(1);
            self.pending += 1;
            if let Some(tx) = self.jobs.get(which) {
                let _ = tx.send(job);
            }
        }
        /// Queues one song row, for the "Add another song" button. While a
        /// playlist converts the song joins it straight away, in its folder.
        fn enqueue_row(&mut self, i: usize) {
            let separate = self.playlist_folders;
            let Some(t) = self.files.get_mut(i) else { return };
            let dir = save_dir(&self.folder, t.dest.as_deref(), separate);
            let web_track = t.web.clone();
            let path = t.path.clone();
            match web_track {
                Some(w) => self.push_job(JobItem::Web(i, w, dir)),
                None => self.push_job(JobItem::Local(i, path, dir)),
            }
        }
        /// Tries a single failed song again without touching the rest of the queue.
        fn retry_one(&mut self, i: usize) {
            let separate = self.playlist_folders;
            let Some(t) = self.files.get_mut(i) else { return };
            t.result = None;
            t.phase = None;
            t.progress = 0.0;
            t.preview = false;
            t.include = true;
            let web_track = t.web.clone();
            let path = t.path.clone();
            let dir = save_dir(&self.folder, t.dest.as_deref(), separate);
            if self.rx.is_none() {
                self.batch = (0, 0, 0);
            }
            match web_track {
                Some(w) => self.push_job(JobItem::Web(i, w, dir)),
                None => self.push_job(JobItem::Local(i, path, dir)),
            }
        }
        /// Puts remembered failures back in the queue, skipping any already there.
        /// Returns the row numbers, so a single one can be started on its own.
        fn queue_remembered(&mut self, keys: &[String]) -> Vec<usize> {
            let mut rows = Vec::new();
            for k in keys {
                let Some(f) = self.memory.failed_entry(k).cloned() else {
                    continue;
                };
                let w = memory::Memory::retry(&f);
                let known = self.files.iter().position(|t| {
                    t.web
                        .as_ref()
                        .is_some_and(|x| !x.page.is_empty() && x.page == w.page)
                });
                if let Some(i) = known {
                    self.files[i].include = true;
                    rows.push(i);
                    continue;
                }
                self.files.push(Track {
                    path: PathBuf::new(),
                    result: None,
                    include: true,
                    web: Some(w),
                    phase: None,
                    preview: false,
                    locate_note: None,
                    lock: None,
                    dest: None,
                    progress: 0.0,
                });
                rows.push(self.files.len() - 1);
            }
            rows
        }
        /// Looks every queued song up in the open catalogues, so a full copy is
        /// ready before downloading. Songs that are already located are left be.
        fn locate_all(&mut self) {
            let targets: Vec<(usize, web::WebTrack)> = self
                .files
                .iter()
                .enumerate()
                .filter_map(|(i, t)| {
                    let w = t.web.as_ref()?;
                    if w.found.is_some() {
                        None
                    } else {
                        Some((i, w.clone()))
                    }
                })
                .collect();
            if targets.is_empty() {
                return;
            }
            self.locate_batch = (0, 0);
            let (tx, rx) = channel::<web::LocateMsg>();
            self.locate_rx = Some(rx);
            std::thread::spawn(move || {
                for (i, w) in targets {
                    if tx
                        .send(web::LocateMsg::Phase(i, "Locating\u{2026}".into()))
                        .is_err()
                    {
                        return;
                    }
                    let res = web::locate(&w);
                    if tx.send(web::LocateMsg::Done(i, res)).is_err() {
                        return;
                    }
                }
            });
        }
        /// Drops converted songs whose file has gone. Runs at most every few
        /// seconds: the folder is small, but the check touches the disk.
        fn prune_now_and_then(&mut self) {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            if now.saturating_sub(self.pruned_at) < 4 {
                return;
            }
            self.pruned_at = now;
            if self.memory.prune_missing() > 0 {
                memory::save(&self.memory);
            }
        }

        /// Tells the person what the locator found and how to use it.
        fn finish_locate(&mut self) {
            let (placed, missed) = self.locate_batch;
            self.locate_batch = (0, 0);
            if placed + missed == 0 {
                return;
            }
            let mut msg = if placed == 0 {
                "No full copies turned up this time.".to_string()
            } else {
                format!(
                    "Found a full copy for {placed} song{}. Click Download & convert to save them.",
                    if placed == 1 { "" } else { "s" }
                )
            };
            if missed > 0 && placed > 0 {
                msg.push_str(&format!(
                    " {missed} still need a search - hover their status to see why."
                ));
            }
            if placed == 0 {
                msg.push_str(" Download & convert still searches for every song.");
            }
            self.notice = Some(Notice {
                kind: if placed > 0 {
                    NoticeKind::Good
                } else {
                    NoticeKind::Info
                },
                text: msg,
                retry: false,
            });
        }
        /// Fills the queue with the three states a run can end in, for pictures.
        fn demo(&mut self) {
            for (title, artist, service) in [
                ("Midnight City", "M83", "spotify"),
                ("Dreams", "Fleetwood Mac", "apple"),
                ("Redbone", "Childish Gambino", "deezer"),
                ("Teardrop", "Massive Attack", "spotify"),
            ] {
                self.files.push(Track {
                    path: PathBuf::new(),
                    result: None,
                    include: true,
                    web: Some(web::WebTrack::blank(
                        title.into(),
                        artist.into(),
                        service,
                        format!("https://example.com/{service}/{title}"),
                    )),
                    phase: None,
                    preview: false, locate_note: None, lock: None, dest: None,
                    progress: 0.0,
                });
            }
            self.files[1].result = Some(Ok(self.folder.join("Fleetwood Mac - Dreams.mp3")));
            self.files[1].preview = true;
            if let Some(w) = self.files[0].web.as_mut() {
                w.found = Some(web::Found {
                    url: "https://www.youtube.com/watch?v=demo".into(),
                    title: "M83 - Midnight City (Audio)".into(),
                    via: "the Apple catalogue".into(),
                    duration: 244,
                });
            }
            self.files.insert(
                2,
                Track {
                    path: self.folder.join("Blue in Green.m4p"),
                    result: None,
                    include: true,
                    web: None,
                    phase: None,
                    preview: false,
                    locate_note: None,
                    lock: Some(drm::Lock {
                        kid: Some("1f2e3d4c5b6a79880f1e2d3c4b5a6978".into()),
                        scheme: "cenc".into(),
                    }),
                    dest: None,
                    progress: 0.0,
                },
            );
            self.files[3].locate_note = Some("The open catalogues couldn't place this song.".into());
            self.files[3].result = Some(Err(
                "Couldn't save this song. The source refused the request (HTTP Error 403). It can be retried later."
                    .into(),
            ));
            self.files[4].result = Some(Ok(self.folder.join("Massive Attack - Teardrop.mp3")));
            for i in [1, 4] {
                if let Some(w) = self.files[i].web.clone() {
                    if let Some(Ok(p)) = self.files[i].result.clone() {
                        let remember = !self.files[i].preview;
                        self.memory.saved(&w, &p, remember);
                    }
                }
            }
            if let Some(w) = self.files[3].web.clone() {
                self.memory
                    .missed(&w, "The source refused the request (HTTP 403).");
                self.memory
                    .missed(&w, "The source refused the request (HTTP 403).");
            }
            let extra = web::WebTrack::blank(
                "Windowlicker".into(),
                "Aphex Twin".into(),
                "apple",
                "https://music.apple.com/album/windowlicker".into(),
            );
            self.memory
                .missed(&extra, "Only a short official preview was offered.");
            self.batch = (2, 1, 1);
            self.finish_batch();
            self.current = Some(0);
        }
        /// Tells the person how the run went and offers a retry for the misses.
        fn finish_batch(&mut self) {
            let (saved, failed, previews) = self.batch;
            self.batch = (0, 0, 0);
            self.pending = 0;
            self.jobs.clear();
            self.converting = None;
            if saved + failed == 0 {
                return;
            }
            // A playlist beside the songs keeps Next/Previous working in a player.
            let mut dirs: Vec<PathBuf> = self
                .files
                .iter()
                .filter_map(|t| match &t.result {
                    Some(Ok(p)) => p.parent().map(Path::to_path_buf),
                    _ => None,
                })
                .collect();
            dirs.sort();
            dirs.dedup();
            let mut lists = 0usize;
            for dir in dirs {
                if playlist_for(&self.files, &dir, None).is_some() {
                    lists += 1;
                }
            }
            let mut msg = format!(
                "{saved} song{} saved to {}.",
                if saved == 1 { "" } else { "s" },
                short_path(&self.folder.to_string_lossy(), 38)
            );
            if lists > 0 {
                msg.push_str(" A Soundloop.m3u playlist sits beside the songs, so Next and Previous work in a media player.");
            }
            if failed > 0 {
                msg.push_str(&format!(
                    " {failed} couldn't be saved - click Retry failed, or find them under Failed songs later."
                ));
            }
            if previews > 0 {
                msg.push_str(&format!(
                    " {previews} came back as a short preview only, because no full copy answered."
                ));
            }
            let locked = self
                .files
                .iter()
                .filter(|t| t.lock.is_some() && !matches!(t.result, Some(Ok(_))))
                .count();
            if locked > 0 {
                msg.push_str(&format!(
                    " {locked} copy-protected song{} need{} a key under File - Decryption keys.",
                    if locked == 1 { "" } else { "s" },
                    if locked == 1 { "s" } else { "" }
                ));
            }
            self.notice = Some(Notice {
                kind: if failed > 0 {
                    NoticeKind::Bad
                } else if previews > 0 || locked > 0 {
                    NoticeKind::Info
                } else {
                    NoticeKind::Good
                },
                text: msg,
                retry: failed > 0,
            });
        }
    }
    impl eframe::App for Studio {
        fn update(&mut self, c: &Context, _: &mut eframe::Frame) {
            self.prune_now_and_then();
            if AUTO.swap(false, std::sync::atomic::Ordering::SeqCst) {
                self.check_in_background();
            }
            if self.startup_check && self.shot.is_none() {
                self.frame += 1;
                c.request_repaint();
                if self.frame >= 120 {
                    c.send_viewport_cmd(ViewportCommand::Close);
                }
            }
            if let Some(path) = &self.shot {
                self.frame += 1;
                c.request_repaint();
                if self.frame == 120 {
                    c.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
                }
                {
                    let events = c.input(|v| v.events.clone());
                    for e in &events {
                        if let Event::Screenshot { image, .. } = e {
                            let data: Vec<_> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
                            image::save_buffer(
                                path,
                                &data,
                                image.width() as _,
                                image.height() as _,
                                image::ColorType::Rgba8,
                            )
                            .unwrap();
                            c.send_viewport_cmd(ViewportCommand::Close);
                        }
                    }
                }
            }
            while let Some(rx) = &self.rx {
                match rx.try_recv() {
                    Ok(web::Job::Done(i, r)) => {
                        self.pending = self.pending.saturating_sub(1);
                        let web = self.files.get(i).and_then(|t| t.web.clone());
                        match r {
                            Ok(saved) => {
                                if let Some(w) = &web {
                                    self.memory.saved(w, &saved.path, !saved.preview);
                                    memory::save(&self.memory);
                                }
                                self.history.push(saved.path.clone());
                                if saved.preview {
                                    self.batch.2 += 1;
                                }
                                self.batch.0 += 1;
                                if let Some(t) = self.files.get_mut(i) {
                                    t.path = saved.path.clone();
                                    t.phase = None;
                                    t.progress = 1.0;
                                    t.preview = saved.preview;
                                    t.lock = None;
                                    t.result = Some(Ok(saved.path));
                                }
                            }
                            Err(e) => {
                                if let Some(w) = &web {
                                    self.memory.missed(w, &e);
                                    memory::save(&self.memory);
                                }
                                self.batch.1 += 1;
                                if let Some(t) = self.files.get_mut(i) {
                                    t.phase = None;
                                    t.result = Some(Err(e));
                                }
                            }
                        }
                        if self.converting == Some(i) {
                            self.converting = self
                                .files
                                .iter()
                                .enumerate()
                                .find(|(j, t)| *j != i && t.include && t.result.is_none() && t.phase.is_some())
                                .or_else(|| {
                                    self.files
                                        .iter()
                                        .enumerate()
                                        .find(|(j, t)| *j != i && t.include && t.result.is_none())
                                })
                                .map(|(j, _)| j);
                        }
                        if self.pending == 0 {
                            self.converting = None;
                                        self.rx = None;
                            self.jobs.clear();
                            self.finish_batch();
                        }
                    }
                    Ok(web::Job::Start(i)) => {
                        self.converting = Some(i);
                        self.current = Some(i);
                        if let Some(t) = self.files.get_mut(i) {
                            if t.phase.is_none() {
                                t.phase = Some("Converting\u{2026}".into());
                            }
                            t.progress = t.progress.max(0.02);
                        }
                    }
                    Ok(web::Job::Phase(i, s)) => {
                        if let Some(t) = self.files.get_mut(i) {
                            t.progress = phase_progress(t.progress, &s);
                            t.phase = Some(s);
                        }
                    }
                    Ok(web::Job::Percent(i, p)) => {
                        if let Some(t) = self.files.get_mut(i) {
                            t.progress = t.progress.max(p.clamp(0.0, 1.0));
                        }
                    }
                    Err(TryRecvError::Disconnected) => {
                        self.rx = None;
                        self.jobs.clear();
                        self.pending = 0;
                        self.finish_batch();
                    }
                    _ => {
                        c.request_repaint_after(Duration::from_millis(90));
                        break;
                    }
                }
            }
            if let Some(rx) = self.import_rx.take() {
                let mut running = true;
                loop {
                    match rx.try_recv() {
                        Ok(web::ImportMsg::Status(s)) => {
                            if let Some(st) = &mut self.import_state {
                                st.text = s;
                            }
                        }
                        Ok(web::ImportMsg::Done(res)) => {
                            running = false;
                            let single = self.import_state.as_ref().is_some_and(|s| s.single);
                            if single {
                                match res {
                                    Ok((_, tracks)) => match tracks.into_iter().next() {
                                        Some(w) => {
                                            let shown = w.display();
                                            let target = self.add_target.take();
                                            let known = !w.page.is_empty()
                                                && self.files.iter().any(|t| {
                                                    t.web.as_ref().map(|x| x.page.as_str())
                                                        == Some(w.page.as_str())
                                                });
                                            if known {
                                                self.notice = Some(Notice {
                                                    kind: NoticeKind::Info,
                                                    text: format!("{shown} is already in the queue."),
                                                    retry: false,
                                                });
                                            } else {
                                                let joining = self.rx.is_some();
                                                self.files.push(Track {
                                                    path: PathBuf::new(),
                                                    result: None,
                                                    include: true,
                                                    phase: None,
                                                    preview: false,
                                                    locate_note: None,
                                                    lock: None,
                                                    dest: target,
                                                    web: Some(w),
                                                    progress: 0.0,
                                                });
                                                let i = self.files.len() - 1;
                                                self.past = false;
                                                self.failures = false;
                                                self.query.clear();
                                                if joining {
                                                    // A playlist is still converting: the
                                                    // song takes its turn with the others.
                                                    self.enqueue_row(i);
                                                } else {
                                                    self.current = Some(i);
                                                }
                                                let text = if joining {
                                                    format!("Added {shown} to the songs converting now.")
                                                } else {
                                                    format!(
                                                        "Imported {shown}. Click Download & convert to save it."
                                                    )
                                                };
                                                self.notice = Some(Notice {
                                                    kind: NoticeKind::Good,
                                                    text,
                                                    retry: false,
                                                });
                                            }
                                            self.song_dialog = None;
                                            self.import_state = None;
                                        }
                                        None => {
                                            self.import_state = Some(ImportState {
                                                running: false,
                                                ok: Some(false),
                                                text: "That link held no song.".into(),
                                                single: true,
                                            });
                                        }
                                    },
                                    Err(e) => {
                                        self.import_state = Some(ImportState {
                                            running: false,
                                            ok: Some(false),
                                            text: e,
                                            single: true,
                                        });
                                    }
                                }
                                break;
                            }
                            match res {
                                Ok((name, tracks)) => {
                                    let mut added = 0usize;
                                    let mut converted = 0usize;
                                    let mut waiting = 0usize;
                                    let mut placed: Vec<String> = Vec::new();
                                    let listed = tracks.len();
                                    for w in tracks {
                                        // Only songs that are not converted yet come in;
                                        // a known failure is welcome back so it can be retried.
                                        if self.memory.is_done(&memory::key(&w)) {
                                            converted += 1;
                                            continue;
                                        }
                                        // A song the list repeats is kept: only one added
                                        // by an earlier import counts as already queued.
                                        let known = !w.page.is_empty()
                                            && !placed.contains(&w.page)
                                            && self.files.iter().any(|t| {
                                                t.web.as_ref().map(|x| x.page.as_str())
                                                    == Some(w.page.as_str())
                                            });
                                        if known {
                                            waiting += 1;
                                            continue;
                                        }
                                        if !w.page.is_empty() {
                                            placed.push(w.page.clone());
                                        }
                                        self.files.push(Track {
                                            path: PathBuf::new(),
                                            result: None,
                                            include: true,
                                            web: Some(w),
                                            phase: None,
                                        preview: false, locate_note: None, lock: None,
                                        dest: Some(web::sanitize(&name)),
                                        progress: 0.0,
                                        });
                                        added += 1;
                                    }
                                    let mut text = if added > 0 {
                                        format!(
                                            "{name} holds {listed} song{}. Imported {added}. Click Download & convert to save them.",
                                            if listed == 1 { "" } else { "s" }
                                        )
                                    } else if converted > 0 {
                                        format!("Every song in {name} has already been converted.")
                                    } else {
                                        "That link held no songs.".into()
                                    };
                                    if added > 0 && converted > 0 {
                                        text.push_str(&format!(
                                            " Skipped {converted} already converted."
                                        ));
                                    }
                                    if added > 0 && waiting > 0 {
                                        text.push_str(&format!(
                                            " Skipped {waiting} already in the queue."
                                        ));
                                    }
                                    self.import_state = Some(ImportState {
                                        running: false,
                                        ok: Some(added > 0 || converted > 0),
                                        text,
                                        single: false,
                                    });
                                    if added > 0 {
                                        self.past = false;
                                        self.failures = false;
                                        self.query.clear();
                                        self.current =
                                            self.files.iter().position(|t| t.include);
                                        self.playlist_dialog = None;
                                        let mut msg = format!(
                                            "{name} holds {listed} song{}. Imported {added}. Click Download & convert to save them.",
                                            if listed == 1 { "" } else { "s" }
                                        );
                                        if converted > 0 {
                                            msg.push_str(&format!(
                                                " Skipped {converted} already converted. If their files have been deleted, Edit > Forget converted songs makes them due again."
                                            ));
                                        }
                                        self.notice = Some(Notice {
                                            kind: NoticeKind::Good,
                                            text: msg,
                                            retry: false,
                                        });
                                    } else if converted > 0 {
                                        self.import_state = self.import_state.take();
                                        self.notice = Some(Notice {
                                            kind: NoticeKind::Info,
                                            text: format!(
                                                "Every song in {name} has already been converted - nothing new to transfer. If the files have been deleted, use Edit > Forget converted songs."
                                            ),
                                            retry: false,
                                        });
                                    }
                                }
                                Err(e) => {
                                    self.import_state = Some(ImportState {
                                        running: false,
                                        ok: Some(false),
                                        text: e,
                                        single: false,
                                    });
                                }
                            }
                            break;
                        }
                        Err(TryRecvError::Disconnected) => {
                            running = false;
                            break;
                        }
                        Err(TryRecvError::Empty) => break,
                    }
                }
                if running {
                    self.import_rx = Some(rx);
                    c.request_repaint_after(Duration::from_millis(120));
                }
            }
            if let Some(rx) = self.transfer_rx.take() {
                let mut running = true;
                loop {
                    match rx.try_recv() {
                        Ok(web::TransferMsg::Status(s)) => {
                            if let Some(st) = &mut self.transfer_state {
                                st.text = s;
                            }
                        }
                        Ok(web::TransferMsg::Done(res)) => {
                            running = false;
                            match res {
                                Ok((summary, folder)) => {
                                    self.transfer_state = Some(ImportState {
                                        running: false,
                                        ok: Some(true),
                                        text: summary.clone(),
                                        single: false,
                                    });
                                    self.notice = Some(Notice {

                                        kind: NoticeKind::Good,
                                        text: summary,
                                        retry: false,
                                    });
                                    if fs::create_dir_all(&folder).is_ok() {
                                        open(&folder);
                                    }
                                }
                                Err(e) => {
                                    self.transfer_state = Some(ImportState {
                                        running: false,
                                        ok: Some(false),
                                        text: e,
                                        single: false,
                                    });
                                }
                            }
                            break;
                        }
                        Err(TryRecvError::Disconnected) => {
                            running = false;
                            break;
                        }
                        Err(TryRecvError::Empty) => break,
                    }
                }
                if running {
                    self.transfer_rx = Some(rx);
                    c.request_repaint_after(Duration::from_millis(120));
                }
            }
            if let Some(rx) = self.device_rx.take() {
                let mut running = true;
                loop {
                    match rx.try_recv() {
                        Ok(DeviceMsg::Status(s)) => {
                            if let Some(d) = &mut self.device_dialog {
                                d.status = Some((true, s));
                            }
                        }
                        Ok(DeviceMsg::Done(res)) => {
                            running = false;
                            let name = self
                                .device_dialog
                                .as_ref()
                                .and_then(|d| d.devices.get(d.sel))
                                .map(|d| d.name.clone())
                                .unwrap_or_else(|| "the player".into());
                            let (ok, text) = match res {
                                Ok(sent) => {
                                    let mut msg = if sent.copied > 0 {
                                        format!(
                                            "Sent {} song{} to {name}.",
                                            sent.copied,
                                            if sent.copied == 1 { "" } else { "s" }
                                        )
                                    } else {
                                        format!("Everything selected was already on {name}.")
                                    };
                                    if sent.already > 0 {
                                        msg.push_str(&format!(
                                            " {} were already there and left as they were.",
                                            sent.already
                                        ));
                                    }
                                    if !sent.failed.is_empty() {
                                        let first = &sent.failed[0];
                                        msg.push_str(&format!(
                                            " {} couldn't be copied ({}: {}).",
                                            sent.failed.len(),
                                            first.0,
                                            first.1
                                        ));
                                    }
                                    if sent.playlist.is_some() {
                                        msg.push_str(" A playlist was saved with them.");
                                    }
                                    (sent.failed.is_empty(), msg)
                                }
                                Err(e) => (false, e),
                            };
                            if let Some(d) = &mut self.device_dialog {
                                d.busy = false;
                                d.status = Some((ok, text.clone()));
                                d.refresh();
                                if d.sel >= d.devices.len() {
                                    d.sel = 0;
                                }
                            }
                            self.notice = Some(Notice {
                                kind: if ok { NoticeKind::Good } else { NoticeKind::Bad },
                                text,
                                retry: false,
                            });
                            break;
                        }
                        Err(TryRecvError::Disconnected) => {
                            running = false;
                            if let Some(d) = &mut self.device_dialog {
                                d.busy = false;
                            }
                            break;
                        }
                        Err(TryRecvError::Empty) => break,
                    }
                }
                if running {
                    self.device_rx = Some(rx);
                    c.request_repaint_after(Duration::from_millis(120));
                }
            }
            if let Some(rx) = self.locate_rx.take() {
                let mut running = true;
                loop {
                    match rx.try_recv() {
                        Ok(web::LocateMsg::Phase(i, s)) => {
                            if let Some(t) = self.files.get_mut(i) {
                                t.phase = Some(s);
                            }
                        }
                        Ok(web::LocateMsg::Done(i, res)) => match res {
                            Ok((w, _)) => {
                                self.locate_batch.0 += 1;
                                if let Some(t) = self.files.get_mut(i) {
                                    t.phase = None;
                                    t.locate_note = None;
                                    t.web = Some(w);
                                }
                            }
                            Err(e) => {
                                self.locate_batch.1 += 1;
                                if let Some(t) = self.files.get_mut(i) {
                                    t.phase = None;
                                    t.locate_note = Some(e);
                                }
                            }
                        },
                        Err(TryRecvError::Disconnected) => {
                            running = false;
                            break;
                        }
                        Err(TryRecvError::Empty) => break,
                    }
                }
                if running {
                    self.locate_rx = Some(rx);
                    c.request_repaint_after(Duration::from_millis(120));
                } else {
                    self.finish_locate();
                }
            }
            if let Some(p) = &mut self.picker {
                p.poll();
                if p.listing.is_some() {
                    c.request_repaint_after(Duration::from_millis(45));
                }
            }
            let busy = self.rx.is_some() || self.locate_rx.is_some();
            if !busy && self.picker.is_none() && self.playlist_dialog.is_none() {
                let paths: Vec<_> = c.input(|i| {
                    i.raw
                        .dropped_files
                        .iter()
                        .filter_map(|d| d.path.clone())
                        .collect()
                });
                if !paths.is_empty() {
                    self.add(paths)
                }
            }
            let mut open_files = false;
            let mut check_update = false;
            let mut uninstall_now = false;
            let mut open_folder = false;
            let mut open_playlist = false;
            let mut open_transfer = false;
            let mut open_device = false;
            let mut locate_click = false;
            let mut clear_queue = false;
            let mut other_action: Option<&str> = None;
            let mut retry_failed = false;
            let mut remove_finished = false;
            let mut forget_converted = false;
            let mut dark_toggle = false;
            let mut close_app = false;

            TopBottomPanel::top("menu")
                .exact_height(30.)
                .frame(Frame::new().fill(pal!(paper)).inner_margin(Margin::symmetric(10, 2)))
                .show(c, |ui| {
                    menu::bar(ui, |ui| {
                        ui.menu_button("File", |ui| {
                            if ui.button("Add files…").clicked() {
                                open_files = true;
                                ui.close_menu();
                            }
                            if ui.button("Import song…").clicked() {
                                self.open_song();
                                ui.close_menu();
                            }
                            if ui.button("Import YouTube video…").clicked() {
                                self.open_video();
                                ui.close_menu();
                            }
                            if ui.button("Import playlist…").clicked() {
                                open_playlist = true;
                                ui.close_menu();
                            }
                            if ui.button("Transfer playlist…").clicked() {
                                open_transfer = true;
                                ui.close_menu();
                            }
                            if ui.button("Send to music player…").clicked() {
                                open_device = true;
                                ui.close_menu();
                            }
                            if ui
                                .add_enabled(
                                    self.locate_rx.is_none()
                                        && self.files.iter().any(|t| {
                                            t.web.as_ref().is_some_and(|w| w.found.is_none())
                                        }),
                                    Button::new("Locate all songs"),
                                )
                                .clicked()
                            {
                                locate_click = true;
                                ui.close_menu();
                            }
                            if ui.button("Choose output folder…").clicked() {
                                open_folder = true;
                                ui.close_menu();
                            }
                            if ui.button("Music services…").clicked() {
                                self.services_draft = Some(self.services.clone());
                                ui.close_menu();
                            }
                            if ui.button("Check for updates…").clicked() {
                                check_update = true;
                                ui.close_menu();
                            }
                            if update::is_installed() && ui.button("Uninstall Soundloop…").clicked() {
                                uninstall_now = true;
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Settings…").clicked() {
                                self.settings = true;
                                self.how = false;
                                self.past = false;
                                self.failures = false;
                                ui.close_menu();
                            }
                            if ui.button("Decryption keys…").clicked() {
                                self.key_dialog = Some(KeyDialog {
                                    text: fs::read_to_string(drm::keys_path()).unwrap_or_default(),
                                    error: None,
                                    saved: false,
                                });
                                ui.close_menu();
                            }
                            if ui
                                .button(format!(
                                    "Failed songs ({})…",
                                    self.memory.failed.len()
                                ))
                                .clicked()
                            {
                                self.past = false;
                                self.failures = true;
                                ui.close_menu();
                            }
                            let look = if self.dark { "light" } else { "dark" };
                            if ui
                                .button(format!("Switch to the {look} look"))
                                .clicked()
                            {
                                dark_toggle = true;
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui
                                .add_enabled(!busy, Button::new("Clear queue"))
                                .clicked()
                            {
                                clear_queue = true;
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Exit").clicked() {
                                close_app = true;
                                ui.close_menu();
                            }
                        });
                        ui.menu_button("Edit", |ui| {
                            if ui
                                .add_enabled(!busy && !self.files.is_empty(), Button::new("Clear queue"))
                                .clicked()
                            {
                                clear_queue = true;
                                ui.close_menu();
                            }
                            if ui
                                .add_enabled(
                                    !busy && self.files.iter().any(|t| matches!(t.result, Some(Ok(_)))),
                                    Button::new("Remove converted from queue"),
                                )
                                .clicked()
                            {
                                remove_finished = true;
                                ui.close_menu();
                            }
                            if ui
                                .add_enabled(
                                    !busy && !self.history.is_empty(),
                                    Button::new("Clear converted list"),
                                )
                                .clicked()
                            {
                                self.history.clear();
                                ui.close_menu();
                            }
                            if ui
                                .add_enabled(
                                    !busy && !self.memory.done.is_empty(),
                                    Button::new(format!(
                                        "Forget converted songs ({})…",
                                        self.memory.done.len()
                                    )),
                                )
                                .on_hover_text(
                                    "Makes every song convertible again. Use it after deleting the saved files, so a redownload is not skipped.",
                                )
                                .clicked()
                            {
                                forget_converted = true;
                                ui.close_menu();
                            }
                        });
                        ui.menu_button("Help", |ui| {
                            if ui.button("How Soundloop works").clicked() {
                                self.past = false;
                                self.failures = false;
                                self.current = None;
                                self.how = true;
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("About Soundloop").clicked() {
                                self.about = true;
                                ui.close_menu();
                            }
                            if ui.button("Supported formats").clicked() {
                                self.about = true;
                                ui.close_menu();
                            }
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("Soundloop {}  ·  {OS_NAME}", APP_VERSION))
                                    .size(11.5)
                                    .color(pal!(gray)),
                            );
                        });
                    });
                });

            TopBottomPanel::top("toolbar")
                .exact_height(58.)
                .frame(
                    Frame::new()
                        .fill(pal!(paper))
                        .inner_margin(Margin::symmetric(14, 8))
                        .stroke(Stroke::new(1_f32, pal!(border))),
                )
                .show(c, |ui| {
                    ui.horizontal_centered(|ui| {
                        if tool_btn(ui, "+  Add files", 112., true) {
                            open_files = true;
                        }
                        if tool_btn(ui, "♪  Import song", 136., false) {
                            self.open_song();
                        }
                        if tool_btn(ui, "♪  Import playlist", 146., false) {
                            open_playlist = true;
                        }
                        let locating = self.locate_rx.is_some();
                        let unlocated = self
                            .files
                            .iter()
                            .filter(|t| {
                                t.include
                                    && t.web.as_ref().is_some_and(|w| w.found.is_none())
                            })
                            .count();
                        if tool_btn(ui, "◎  Locate all songs", 158., false)
                            && !busy
                            && !locating
                            && unlocated > 0
                        {
                            locate_click = true;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let (icon, _tip) = if self.dark {
                                ("\u{2600}  Light", "Switch to the light look")
                            } else {
                                ("\u{263E}  Dark", "Switch to the dark look")
                            };
                            if tool_btn(ui, icon, 92., false) {
                                dark_toggle = true;
                            }
                            // Only the room that is actually left, so the buttons
                            // on the left can never be covered.
                            let room = ui.available_width().clamp(90., 210.);
                            ui.add_sized(
                                [room, 32.],
                                TextEdit::singleline(&mut self.query)
                                    .hint_text("Search the queue…")
                                    .margin(Margin::symmetric(10, 7)),
                            );
                            ui.menu_button("Other", |ui| {
                                if ui.button("Output folder").clicked() {
                                    other_action = Some("folder");
                                    ui.close_menu();
                                }
                                if ui
                                    .add_enabled(
                                        !busy && !self.files.is_empty(),
                                        Button::new("-  Clear queue"),
                                    )
                                    .clicked()
                                {
                                    other_action = Some("clear");
                                    ui.close_menu();
                                }
                            });
                        });
                    });
                });

            SidePanel::left("library")
                .exact_width(208.)
                .resizable(false)
                .frame(
                    Frame::new()
                        .fill(pal!(paper))
                        .inner_margin(Margin {
                            left: 12,
                            right: 12,
                            top: 14,
                            bottom: 12,
                        })
                        .stroke(Stroke::new(1_f32, pal!(border))),
                )
                .show(c, |ui| {
                    // The two rows at the foot are always drawn, whatever the
                    // window height; the lists above give up their room instead.
                    let foot = 68.;
                    let list_h = (ui.available_height() - foot).max(90.);
                    ScrollArea::vertical()
                        .id_salt("library-lists")
                        .max_height(list_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                        ui.label(RichText::new("LIBRARY").size(10.5).strong().color(pal!(gray)));
                    ui.add_space(4.);
                    if nav_row(ui, "Music", Some(self.files.len()), !self.past && !self.failures && !self.how && !self.settings) {
                        self.past = false;
                        self.failures = false;
                        self.how = false;
                        self.settings = false;
                    }
                    if nav_row(ui, "Converted", Some(self.history.len()), self.past) {
                        self.past = true;
                        self.failures = false;
                        self.how = false;
                    }
                    if nav_row(ui, "Failed songs", Some(self.memory.failed.len()), self.failures) {
                        self.past = false;
                        self.failures = true;
                        self.how = false;
                    }
                    ui.add_space(14.);
                    ui.label(RichText::new("PLAYLISTS").size(10.5).strong().color(pal!(gray)));
                    ui.add_space(4.);
                    // Dragged into whatever order the person likes; the order is
                    // kept in the settings. A press only becomes a drag once the
                    // pointer has moved a little, so a plain click still opens the row.
                    let mut rows: Vec<Rect> = Vec::new();
                    let order = self.side.clone();
                    let mut landed: Option<(usize, bool)> = None;
                    let mut pressed = false;
                    let held = c.pointer_latest_pos();
                    let away = match (self.side_press, held) {
                        (Some(from), Some(p)) => p.distance(from) > 4.,
                        _ => false,
                    };
                    let carrying = self.side_from.is_some() && away;
                    if !away && c.input(|i| !i.pointer.primary_down()) {
                        self.side_from = None;
                    }
                    for (n, item) in order.iter().enumerate() {
                        let lifted = self.side_from == Some(n);
                        let (resp, rect) = nav_row_drag(ui, item.label(), lifted);
                        rows.push(rect);
                        if resp.hovered() && c.input(|i| i.pointer.primary_pressed()) {
                            self.side_from = Some(n);
                            self.side_press = held;
                            pressed = true;
                        }
                        // A click opens the row, unless it was pressed or dragged.
                        if resp.clicked() && !carrying && !pressed {
                            match item {
                                SideItem::Song => self.open_song(),
                                SideItem::Playlist => open_playlist = true,
                                SideItem::Transfer => open_transfer = true,
                                SideItem::Video => self.open_video(),
                                SideItem::Player => open_device = true,
                            }
                        }
                    }
                    if let (Some(from), Some(_)) = (self.side_from, order.first()) {
                        if let Some(label) = order.get(from).map(|i| i.label()) {
                            paint_dragged(ui, label);
                        }
                    }

                    // The nearest row to the pointer, so a drop below the last row
                    // (or above the first) still lands somewhere instead of nowhere.
                    if carrying {
                        if let Some(p) = c.pointer_latest_pos() {
                            let mut best: Option<(usize, f32)> = None;
                            for (n, rect) in rows.iter().enumerate() {
                                let d = (p.y - rect.center().y).abs();
                                if best.map(|(_, far)| d < far).unwrap_or(true) {
                                    best = Some((n, d));
                                }
                            }
                            if let Some((n, d)) = best {
                                if d <= 24. {
                                    let rect = rows[n];
                                    let below = p.y > rect.center().y;
                                    let y = if below {
                                        rect.bottom() - 1.
                                    } else {
                                        rect.top() + 1.
                                    };
                                    ui.painter()
                                        .hline(rect.x_range(), y, Stroke::new(2_f32, pal!(accent)));
                                    landed = Some((n, below));
                                }
                            }
                        }
                    }
                    // Released after a drag: put the row where the line showed.
                    if self.side_from.is_some() && away && c.input(|i| !i.pointer.primary_down()) {
                        if let (Some(from), Some((onto, below))) = (self.side_from, landed) {
                            self.side = moved_to(&order, from, onto, below);
                            self.side_from = None;
                            self.side_press = None;
                            save_settings(
                                &self.services,
                                self.services_open,
                                self.output_open,
                                self.playlist_folders,
                                self.dark,
                                &side_order_keys(&self.side),
                                &self.updates_from,
                                self.updates_check,
                            );
                        }
                    }
                    ui.label(
                        RichText::new("Drag a button to reorder it. Paste a link, or type a song name, to import one song. Importing a playlist reads its whole track list, or match exported lists to files in Music.")
                            .size(11.5)
                            .color(pal!(gray)),
                    );
                    ui.add_space(8.);
                    ui.label(
                        RichText::new("Transfer moves a playlist's songs to another service as matched, ready-to-import links. Send copies finished songs to an iPod or player.")
                            .size(11.5)
                            .color(pal!(gray)),
                    );
                    ui.add_space(14.);
                    let mut toggle_services = false;
                    ui.horizontal(|ui| {
                        let (r, res) = ui.allocate_exact_size(
                            vec2(ui.available_width(), 22.),
                            Sense::click(),
                        );
                        ui.painter().text(
                            r.left_center(),
                            Align2::LEFT_CENTER,
                            "MUSIC SERVICES",
                            FontId::proportional(10.5),
                            pal!(gray),
                        );
                        if res.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            toggle_services = true;
                        }
                        if !self.services.is_empty() {
                            ui.painter().text(
                                r.right_center() - vec2(16., 0.),
                                Align2::RIGHT_CENTER,
                                self.services.len().to_string(),
                                FontId::proportional(10.),
                                pal!(gray),
                            );
                        }
                        ui.painter().text(
                            r.right_center() - vec2(16., 0.),
                            Align2::RIGHT_CENTER,
                            "",
                            FontId::proportional(10.),
                            pal!(gray),
                        );
                        // Chevron drawn by hand: the default font has no arrow glyph.
                        let c0 = r.right_center() + vec2(-6., 0.);
                        let stroke = Stroke::new(1.4_f32, pal!(gray));
                        if self.services_open {
                            ui.painter().line_segment([c0 + vec2(-3., -2.), c0 + vec2(0., 1.5)], stroke);
                            ui.painter().line_segment([c0 + vec2(0., 1.5), c0 + vec2(3., -2.)], stroke);
                        } else {
                            ui.painter().line_segment([c0 + vec2(-1.5, -3.), c0 + vec2(2., 0.)], stroke);
                            ui.painter().line_segment([c0 + vec2(2., 0.), c0 + vec2(-1.5, 3.)], stroke);
                        }
                    });
                    if toggle_services {
                        self.services_open = !self.services_open;
                        save_settings(&self.services, self.services_open, self.output_open, self.playlist_folders, self.dark, &side_order_keys(&self.side), &self.updates_from, self.updates_check);
                    }
                    if self.services_open {
                        ui.add_space(2.);
                        let room = (ui.available_height() - 74.).max(64.);
                        ScrollArea::vertical()
                            .id_salt("services")
                            .auto_shrink([false, false])
                            .max_height(room)
                            .show(ui, |ui| {
                                if self.services.is_empty() {
                                    ui.label(
                                        RichText::new("No services added yet.")
                                            .size(11.5)
                                            .color(pal!(gray)),
                                    );
                                    ui.add_space(2.);
                                }
                                for service in SERVICES.iter().filter(|s| self.services.contains(s.id)) {
                                    let (r, res) = ui.allocate_exact_size(
                                        vec2(ui.available_width(), 28.),
                                        Sense::click(),
                                    );
                                    if res.hovered() {
                                        ui.painter().rect_filled(r, 5, pal!(soft));
                                    }
                                    ui.painter().circle_filled(
                                        r.left_center() + vec2(9., 0.),
                                        3.5,
                                        service.col,
                                    );
                                    ui.painter().text(
                                        r.left_center() + vec2(20., 0.),
                                        Align2::LEFT_CENTER,
                                        service.label,
                                        FontId::proportional(12.5),
                                        pal!(ink),
                                    );
                                    ui.painter().text(
                                        r.right_center() - vec2(2., 0.),
                                        Align2::RIGHT_CENTER,
                                        "×",
                                        FontId::proportional(12.),
                                        pal!(gray),
                                    );
                                    if res.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                        c.open_url(OpenUrl::new_tab(format!(
                                            "https://{}",
                                            service.url
                                        )));
                                    }
                                }
                            });
                            ui.add_space(2.);
                        }
                    });

                ui.add_space(2.);
                if nav_row(ui, "+  Add services…", None, false) {
                    self.services_draft = Some(self.services.clone());
                }
                if nav_row(ui, "\u{2699}  Settings…", None, self.settings) {
                    self.settings = true;
                    self.past = false;
                    self.failures = false;
                    self.how = false;
                    self.current = None;
                }
            });

        CentralPanel::default()
            .frame(Frame::new().fill(pal!(dim)).inner_margin(16))
            .show(c, |ui| {
                if let Some(notice) = &self.notice {
                    let (bg, border, dot, fg) = match notice.kind {
                        NoticeKind::Good => (
                            pal!(good_bg),
                            Color32::from_rgb(185, 227, 211),
                            pal!(good),
                            pal!(good_ink),
                        ),
                        NoticeKind::Info => (Color32::from_rgb(242, 245, 250), pal!(border), pal!(gray), pal!(ink)),
                        NoticeKind::Bad => (
                            pal!(bad_bg),
                            Color32::from_rgb(243, 198, 205),
                            pal!(bad),
                            pal!(bad_ink),
                        ),
                    };
                    let mut dismiss = false;
                    Frame::new()
                        .fill(bg)
                        .stroke(Stroke::new(1_f32, border))
                        .corner_radius(7)
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (dot_rect, _) =
                                    ui.allocate_exact_size(vec2(10., 18.), Sense::hover());
                                ui.painter().circle_filled(dot_rect.center(), 3.5, dot);
                                let buttons = if notice.retry && !busy { 104. } else { 26. };
                                let text_w = (ui.available_width() - buttons - 8.).max(120.);
                                ui.allocate_ui_with_layout(
                                    vec2(text_w, 18.),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        ui.add(
                                            Label::new(
                                                RichText::new(&notice.text).size(13.).color(fg),
                                            )
                                            .wrap(),
                                        );
                                    },
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui
                                        .add(
                                            Button::new(RichText::new("-").size(17.).color(pal!(gray)))
                                                .frame(false),
                                        )
                                        .on_hover_text("Dismiss")
                                        .clicked()
                                    {
                                        dismiss = true;
                                    }
                                    if notice.retry && !busy {
                                        let retry = ui
                                            .add(
                                                Button::new(
                                                    RichText::new("Retry failed")
                                                        .size(12.5)
                                                        .color(fg),
                                                )
                                                .fill(Color32::from_white_alpha(150))
                                                .corner_radius(6),
                                            )
                                            .on_hover_text("Try the failed songs again")
                                            .clicked();
                                        if retry {
                                            retry_failed = true;
                                        }
                                    }
                                });
                            });
                        });
                    if dismiss {
                        self.notice = None;
                    }
                    ui.add_space(10.);
                }

                let (title, subtitle, detail) = if self.failures {
                    let n = self.memory.failed.len();
                    (
                        "Failed songs".to_string(),
                        format!(
                            "{n} song{} kept so you can try again",
                            if n == 1 { "" } else { "s" }
                        ),
                        "This list survives restarts. Trying again uses the same sources; a saved song leaves it."
                            .to_string(),
                    )
                } else if self.past {
                    (
                        "Converted files".to_string(),
                        format!(
                            "{} file{} finished this session",
                            self.history.len(),
                            if self.history.len() == 1 { "" } else { "s" }
                        ),
                        "Click a row to open the converted file.".to_string(),
                    )
                } else if let Some((at, t)) = self
                    .converting
                    .filter(|_| busy)
                    .and_then(|i| self.files.get(i).map(|t| (i, t)))
                    .or_else(|| self.current.and_then(|i| self.files.get(i).map(|t| (i, t))))
                {
                    let saving = busy && self.converting == Some(at);
                    let name = t.display_name();
                    let kind = t.kind();
                    let size = t.size();
                    let found = t.web.as_ref().and_then(|w| w.found.as_ref());
                    let state = match &t.result {
                        Some(Ok(p)) if t.preview => {
                            format!("Saved as a short preview only: {}", p.display())
                        }
                        Some(Ok(p)) => format!("Converted to {}", p.display()),
                        Some(Err(_)) => {
                            "Failed - hover the status to read why, or click the arrow to try again.".to_string()
                        }
                        None if saving => format!(
                            "Saving this song now - {:.0}% done. The name changes with every song.",
                            t.progress * 100.0
                        ),
                        None if found.is_some() => {
                            let f = found.unwrap();
                            format!("Located in {}: {} - ready to save in full.", f.via, f.title)
                        }
                        None if busy => "Waiting in the download and conversion queue…".to_string(),
                        None if t.web.is_some() => {
                            "From a link - click Download & convert to fetch and save it.".to_string()
                        }
                        None => "Choose a format below, then click Download & convert.".to_string(),
                    };
                    let mut sub = String::new();
                    if saving {
                        sub.push_str("SAVING NOW");
                    }
                    for part in [kind.as_str(), size.as_str()] {
                        if part.is_empty() {
                            continue;
                        }
                        if !sub.is_empty() {
                            sub.push_str("  ·  ");
                        }
                        sub.push_str(part);
                    }
                    (name, sub, state)
                } else {
                    (
                        "Soundloop Converter".to_string(),
                        "Add audio files you own to start a conversion.".to_string(),
                        format!(
                            "Output: {}  ·  {}",
                            FORM[self.fmt],
                            quality_name(self.fmt, self.quality)
                        ),
                    )
                };
                // The guide brings its own big header, so the queue header
                // would only repeat it.
                if !self.how && !self.settings {
                    let ready = self
                        .files
                        .iter()
                        .filter(|t| t.include && !matches!(t.result, Some(Ok(_))))
                        .count();
                    let playlist_run = busy
                        && !self.failures
                        && !self.past
                        && self.files.iter().any(|t| t.include && t.dest.is_some());
                    let mut add_song = false;
                    Frame::new()
                        .fill(pal!(paper))
                        .stroke(Stroke::new(1_f32, pal!(border)))
                        .corner_radius(10)
                        .inner_margin(14)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                logo_art(ui, self.logo.as_ref(), 92.);
                                ui.add_space(8.);
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(title).size(21.).strong().color(pal!(ink)));
                                    ui.add_space(3.);
                                    ui.label(RichText::new(subtitle).size(12.5).color(pal!(gray)));
                                    ui.label(RichText::new(detail).size(12.5).color(pal!(gray)));
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let (badge, _) =
                                        ui.allocate_exact_size(vec2(76., 28.), Sense::hover());
                                    ui.painter().rect_filled(badge, 6, pal!(select));
                                    ui.painter().text(
                                        badge.center(),
                                        Align2::CENTER_CENTER,
                                        format!("{ready} ready"),
                                        FontId::proportional(12.5),
                                        pal!(accent),
                                    );
                                    if playlist_run {
                                        ui.add_space(8.);
                                        if action_btn(ui, "+  Add another song", 158., false, true) {
                                            add_song = true;
                                        }
                                    }
                                });
                            });
                        });
                    if add_song {
                        let dest = self
                            .current
                            .and_then(|i| self.files.get(i))
                            .and_then(|t| t.dest.clone())
                            .or_else(|| self.files.iter().find_map(|t| t.dest.clone()));
                        self.open_add_song(dest);
                    }
                    ui.add_space(12.);
                } else if self.settings {
                    self.settings_screen(ui);
                } else {
                    self.how_screen(ui);
                }

                if self.how || self.settings {
                    // The guide and Settings draw themselves above the queue.
                } else if self.failures {
                    let mut retry_all = false;
                    let mut forget_all = false;
                    let mut retry_key: Option<String> = None;
                    let mut forget_key: Option<String> = None;
                    ui.horizontal(|ui| {
                        if action_btn(
                            ui,
                            "↻  Try all again",
                            132.,
                            true,
                            !busy && !self.memory.failed.is_empty(),
                        ) {
                            retry_all = true;
                        }
                        if action_btn(
                            ui,
                            "Forget all",
                            88.,
                            false,
                            !busy && !self.memory.failed.is_empty(),
                        ) {
                            forget_all = true;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new("Kept on this PC only")
                                    .size(11.5)
                                    .color(pal!(gray)),
                            );
                        });
                    });
                    ui.add_space(6.);
                    let list_h = (ui.available_height() - 4.).max(120.);
                    Frame::new()
                        .fill(pal!(paper))
                        .stroke(Stroke::new(1_f32, pal!(border)))
                        .corner_radius(8)
                        .inner_margin(Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.set_min_height(list_h);
                            ScrollArea::vertical()
                                .id_salt("failed-list")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.set_min_height((list_h - 8.).max(100.));
                                    if self.memory.failed.is_empty() {
                                        ui.add_space(70.);
                                        ui.vertical_centered(|ui| {
                                            ui.label(
                                                RichText::new("Nothing to retry")
                                                    .size(15.)
                                                    .strong()
                                                    .color(pal!(ink)),
                                            );
                                            ui.add_space(4.);
                                            ui.label(
                                                RichText::new(
                                                    "Songs that fail to save from a link wait here, so you can try them again later.",
                                                )
                                                .size(12.5)
                                                .color(pal!(gray)),
                                            );
                                        });
                                    } else {
                                        ui.add_space(2.);
                                        for f in &self.memory.failed {
                                            let key = f.key.clone();
                                            let service = SERVICES
                                                .iter()
                                                .find(|s| s.id == f.service)
                                                .map(|s| s.label)
                                                .unwrap_or("Link");
                                            let name = if f.artist.is_empty() {
                                                f.title.clone()
                                            } else {
                                                format!("{} - {}", f.artist, f.title)
                                            };
                                            let why = if f.why.is_empty() {
                                                "The source refused it.".to_string()
                                            } else {
                                                f.why.clone()
                                            };
                                            let meta = format!(
                                                "{} · {} · tried {} time{} · {}",
                                                service,
                                                self.memory.when(f.at),
                                                f.tries,
                                                if f.tries == 1 { "" } else { "s" },
                                                short_name(&why, 74)
                                            );
                                            Frame::new()
                                                .inner_margin(Margin::symmetric(8, 5))
                                                .corner_radius(6)
                                                .show(ui, |ui| {
                                                    ui.horizontal(|ui| {
                                                        ui.vertical(|ui| {
                                                            ui.label(
                                                                RichText::new(short_name(&name, 70))
                                                                    .size(13.)
                                                                    .strong()
                                                                    .color(pal!(ink)),
                                                            );
                                                            ui.label(
                                                                RichText::new(meta)
                                                                    .size(11.5)
                                                                    .color(pal!(bad)),
                                                            );
                                                        });
                                                        ui.with_layout(
                                                            Layout::right_to_left(Align::Center),
                                                            |ui| {
                                                                if small_link(ui, "Forget") {
                                                                    forget_key = Some(key.clone());
                                                                }
                                                                if !busy && small_link(ui, "Try again") {
                                                                    retry_key = Some(key.clone());
                                                                }
                                                            },
                                                        );
                                                    });
                                                });
                                        }
                                        ui.add_space(4.);
                                    }
                                });
                        });
                    if forget_all {
                        self.memory.forget_all();
                        memory::save(&self.memory);
                    }
                    if let Some(k) = forget_key {
                        self.memory.forget(&k);
                        memory::save(&self.memory);
                    }
                    if retry_all && !busy {
                        let keys: Vec<String> =
                            self.memory.failed.iter().map(|f| f.key.clone()).collect();
                        if !self.queue_remembered(&keys).is_empty() {
                            self.run();
                        }
                    } else if let Some(k) = retry_key {
                        if !busy {
                            if let Some(i) = self.queue_remembered(&[k]).first().copied() {
                                self.retry_one(i);
                            }
                        }
                    }
                } else if self.past {
                    let mut open_path: Option<PathBuf> = None;
                    let list_h = (ui.available_height() - 4.).max(120.);
                    Frame::new()
                        .fill(pal!(paper))
                        .stroke(Stroke::new(1_f32, pal!(border)))
                        .corner_radius(8)
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.set_min_height(list_h);
                            ScrollArea::vertical()
                                .id_salt("history-list")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.set_min_height((list_h - 8.).max(100.));
                                    if self.history.is_empty() {
                                        ui.add_space(80.);
                                        ui.vertical_centered(|ui| {
                                            ui.label(
                                                RichText::new("No converted files yet")
                                                    .size(15.)
                                                    .strong()
                                                    .color(pal!(ink)),
                                            );
                                            ui.add_space(4.);
                                            ui.label(
                                                RichText::new(
                                                    "Finished tracks will be listed here.",
                                                )
                                                .size(12.5)
                                                .color(pal!(gray)),
                                            );
                                        });
                                    } else {
                                        for (i, p) in self.history.iter().enumerate().rev() {
                                            let (r, resp) = ui.allocate_exact_size(
                                                vec2(ui.available_width(), 32.),
                                                Sense::click(),
                                            );
                                            if resp.hovered() {
                                                ui.painter().rect_filled(r, 5, pal!(soft));
                                            }
                                            let name = p
                                                .file_name()
                                                .map(|n| n.to_string_lossy().into_owned())
                                                .unwrap_or_else(|| p.display().to_string());
                                            ui.painter().text(
                                                r.left_center() + vec2(8., 0.),
                                                Align2::LEFT_CENTER,
                                                format!("{:02}", i + 1),
                                                FontId::proportional(11.5),
                                                pal!(gray),
                                            );
                                            ui.painter().text(
                                                r.left_center() + vec2(38., 0.),
                                                Align2::LEFT_CENTER,
                                                short_name(&name, 68),
                                                FontId::proportional(13.),
                                                pal!(ink),
                                            );
                                            ui.painter().text(
                                                r.right_center() - vec2(8., 0.),
                                                Align2::RIGHT_CENTER,
                                                "Open ×",
                                                FontId::proportional(12.),
                                                pal!(accent),
                                            );
                                            if resp
                                                .on_hover_cursor(CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                open_path = Some(p.clone());
                                            }
                                        }
                                    }
                                });
                        });
                    if let Some(p) = open_path {
                        play_song(&self.files, &p);
                    }
                } else if self.files.is_empty() {
                    let h = ui.available_height().min(300.).max(150.);
                    let (r, res) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
                    let paint = ui.painter();
                    paint.rect_filled(r, 10, pal!(paper));
                    paint.rect_stroke(
                        r,
                        10,
                        Stroke::new(1_f32, pal!(border)),
                        StrokeKind::Inside,
                    );
                    let mid = r.center();
                    for i in -28i32..=28 {
                        let x = i as f32;
                        let bh = 4. + (x * 0.62).cos().abs() * (1. - x.abs() / 29.) * 40.;
                        paint.rect_filled(
                            Rect::from_center_size(mid + vec2(x * 7., -52.), vec2(3.5, bh)),
                            2,
                            pal!(accent).gamma_multiply(0.35 + (x.abs() / 29.) * 0.25),
                        );
                    }
                    paint.text(
                        mid + vec2(0., 10.),
                        Align2::CENTER_CENTER,
                        "Drop audio files you own here",
                        FontId::proportional(20.),
                        pal!(ink),
                    );
                    paint.text(
                        mid + vec2(0., 38.),
                        Align2::CENTER_CENTER,
                        "or click to add files",
                        FontId::proportional(13.5),
                        pal!(accent),
                    );
                    paint.text(
                        mid + vec2(0., 66.),
                        Align2::CENTER_CENTER,
                        "MP3   /   FLAC   /   WAV   /   M4A   /   OGG   /   AIFF",
                        FontId::proportional(11.5),
                        pal!(gray),
                    );
                    paint.text(
                        mid + vec2(0., 90.),
                        Align2::CENTER_CENTER,
                        "Copy-protected songs stay locked until you paste their key (File - Decryption keys). Finished songs can be sent to an iPod or player below.",
                        FontId::proportional(11.5),
                        pal!(gray),
                    );
                    if res.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        open_files = true;
                    }
                } else {
                    let full_w = ui.available_width();
                    let cb_w = 34.;
                    let idx_w = 34.;
                    let kind_w = 62.;
                    let size_w = 78.;
                    let prog_w = 112.;
                    let status_w = 108.;
                    let act_w = 64.;
                    let name_w =
                        (full_w - cb_w - idx_w - kind_w - size_w - prog_w - status_w - act_w - 16.)
                            .max(120.);
                    let all_included =
                        !self.files.is_empty() && self.files.iter().all(|t| t.include);
                    Frame::new()
                        .fill(pal!(soft))
                        .stroke(Stroke::new(1_f32, pal!(border)))
                        .corner_radius(8)
                        .inner_margin(Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            let (hrect, _) =
                                ui.allocate_exact_size(vec2(ui.available_width(), 20.), Sense::hover());
                            let cb = Rect::from_center_size(
                                pos2(hrect.left() + cb_w / 2., hrect.center().y),
                                vec2(15., 15.),
                            );
                            let cb_resp =
                                ui.interact(cb, ui.id().with("select-all"), Sense::click());
                            if all_included {
                                ui.painter().rect_filled(cb, 3, pal!(accent));
                                ui.painter().line_segment(
                                    [cb.left_center() + vec2(3.5, 0.5), cb.center() + vec2(-1., 4.)],
                                    Stroke::new(2_f32, pal!(paper)),
                                );
                                ui.painter().line_segment(
                                    [cb.center() + vec2(-1., 4.), cb.right_center() + vec2(-3., -4.)],
                                    Stroke::new(2_f32, pal!(paper)),
                                );
                            } else {
                                ui.painter().rect_stroke(
                                    cb,
                                    3,
                                    Stroke::new(1.2_f32, pal!(gray)),
                                    StrokeKind::Inside,
                                );
                            }
                            if cb_resp.clicked() {
                                let next = !all_included;
                                for t in &mut self.files {
                                    t.include = next;
                                }
                            }
                            let mut hx = hrect.left() + cb_w;
                            for (label, width, right) in [
                                ("#", idx_w, false),
                                ("Name", name_w, false),
                                ("Type", kind_w, false),
                                ("Size", size_w, true),
                                ("Progress", prog_w, false),
                                ("Status", status_w, false),
                            ] {
                                let tx = if right { hx + width - 8. } else { hx };
                                ui.painter().text(
                                    pos2(tx, hrect.center().y),
                                    if right {
                                        Align2::RIGHT_CENTER
                                    } else {
                                        Align2::LEFT_CENTER
                                    },
                                    label,
                                    FontId::proportional(11.5),
                                    pal!(gray),
                                );
                                hx += width;
                            }
                            ui.painter().text(
                                pos2(hrect.right() - 4., hrect.center().y),
                                Align2::RIGHT_CENTER,
                                "Actions",
                                FontId::proportional(11.5),
                                pal!(gray),
                            );
                        });
                    let q = self.query.trim().to_lowercase();
                    let list_h = (ui.available_height() - 2.).max(120.);
                    let mut toggle: Option<usize> = None;
                    let mut select: Option<usize> = None;
                    let mut remove: Option<usize> = None;
                    let mut retry_row: Option<usize> = None;
                    let mut play: Option<PathBuf> = None;
                    let mut key_click = false;
                    Frame::new()
                        .fill(pal!(paper))
                        .stroke(Stroke::new(1_f32, pal!(border)))
                        .corner_radius(8)
                        .inner_margin(Margin::symmetric(8, 2))
                        .show(ui, |ui| {
                            ScrollArea::vertical()
                                .id_salt("queue-list")
                                .auto_shrink([false, false])
                                .max_height(list_h)
                                .show(ui, |ui| {
                                    ui.set_min_height((list_h - 4.).max(100.));
                                    let mut shown = 0usize;
                                    for (i, t) in self.files.iter().enumerate() {
                                        let name = t.display_name();
                                        if !q.is_empty() && !name.to_lowercase().contains(&q) {
                                            continue;
                                        }
                                        shown += 1;
                                        let (rect, resp) = ui.allocate_exact_size(
                                            vec2(ui.available_width(), 34.),
                                            Sense::click(),
                                        );
                                        let bg = if self.current == Some(i) {
                                            pal!(select)
                                        } else if self.converting == Some(i) {
                                            pal!(busy_bg)
                                        } else if resp.hovered() {
                                            pal!(row_hover)
                                        } else if shown % 2 == 0 {
                                            pal!(row)
                                        } else {
                                            pal!(paper)
                                        };
                                        ui.painter().rect_filled(rect, 0, bg);
                                        if self.converting == Some(i) {
                                            ui.painter().rect_filled(
                                                Rect::from_min_size(
                                                    rect.left_top(),
                                                    vec2(3., rect.height()),
                                                ),
                                                0,
                                                pal!(accent),
                                            );
                                        }
                                        ui.painter().line_segment(
                                            [rect.left_bottom(), rect.right_bottom()],
                                            Stroke::new(1_f32, pal!(border)),
                                        );
                                        let mut x = rect.left();
                                        let cb = Rect::from_center_size(
                                            pos2(x + cb_w / 2., rect.center().y),
                                            vec2(15., 15.),
                                        );
                                        let cb_resp = ui.interact(
                                            cb,
                                            ui.id().with(("include", i)),
                                            Sense::click(),
                                        );
                                        if t.include {
                                            ui.painter().rect_filled(cb, 3, pal!(accent));
                                            ui.painter().line_segment(
                                                [
                                                    cb.left_center() + vec2(3.5, 0.5),
                                                    cb.center() + vec2(-1., 4.),
                                                ],
                                                Stroke::new(2_f32, pal!(paper)),
                                            );
                                            ui.painter().line_segment(
                                                [
                                                    cb.center() + vec2(-1., 4.),
                                                    cb.right_center() + vec2(-3., -4.),
                                                ],
                                                Stroke::new(2_f32, pal!(paper)),
                                            );
                                        } else {
                                            ui.painter().rect_stroke(
                                                cb,
                                                3,
                                                Stroke::new(1.2_f32, pal!(gray)),
                                                StrokeKind::Inside,
                                            );
                                        }
                                        x += cb_w;
                                        ui.painter().text(
                                            pos2(x, rect.center().y),
                                            Align2::LEFT_CENTER,
                                            format!("{:02}", i + 1),
                                            FontId::proportional(11.5),
                                            pal!(gray),
                                        );
                                        x += idx_w;
                                        let max_chars = ((name_w - 10.) / 7.).max(8.) as usize;
                                        ui.painter().text(
                                            pos2(x, rect.center().y),
                                            Align2::LEFT_CENTER,
                                            short_name(&name, max_chars),
                                            FontId::proportional(13.),
                                            pal!(ink),
                                        );
                                        x += name_w;
                                        let kind = t.kind();
                                        ui.painter().text(
                                            pos2(x, rect.center().y),
                                            Align2::LEFT_CENTER,
                                            kind,
                                            FontId::proportional(11.5),
                                            pal!(gray),
                                        );
                                        x += kind_w;
                                        let size = t.size();
                                        ui.painter().text(
                                            pos2(x + size_w - 8., rect.center().y),
                                            Align2::RIGHT_CENTER,
                                            size,
                                            FontId::proportional(11.5),
                                            pal!(gray),
                                        );
                                        x += size_w;
                                        let done = matches!(t.result, Some(Ok(_)));
                                        let failed_now = matches!(t.result, Some(Err(_)));
                                        let bar = Rect::from_min_size(
                                            pos2(x + 2., rect.center().y - 3.5),
                                            vec2(prog_w - 46., 7.),
                                        );
                                        ui.painter().rect_filled(
                                            bar,
                                            3.5,
                                            Color32::from_rgb(228, 233, 241),
                                        );
                                        let fill = if done { 1.0 } else { t.progress };
                                        if fill > 0.0 {
                                            let color = if failed_now {
                                                pal!(bad)
                                            } else if done {
                                                pal!(good)
                                            } else {
                                                pal!(accent)
                                            };
                                            ui.painter().rect_filled(
                                                Rect::from_min_size(
                                                    bar.min,
                                                    vec2(bar.width() * fill.clamp(0.0, 1.0), bar.height()),
                                                ),
                                                3.5,
                                                color,
                                            );
                                        }
                                        if fill > 0.0 {
                                            ui.painter().text(
                                                pos2(x + prog_w - 40., rect.center().y),
                                                Align2::LEFT_CENTER,
                                                format!("{:.0}%", fill * 100.0),
                                                FontId::proportional(11.5),
                                                if failed_now { pal!(bad) } else { pal!(gray) },
                                            );
                                        }
                                        x += prog_w;
                                        let status_rect = Rect::from_min_size(
                                            pos2(x, rect.top()),
                                            vec2(status_w, rect.height()),
                                        );
                                        let status_resp = ui.interact(
                                            status_rect,
                                            ui.id().with(("status", i)),
                                            Sense::click(),
                                        );
                                        let (status, color) = if let Some(ph) = &t.phase {
                                            (short_name(ph, 16), pal!(accent))
                                        } else {
                                            let (s, c): (&str, Color32) = match &t.result {
                                                Some(Ok(_)) if t.preview => ("Preview", pal!(folder)),
                                                Some(Ok(_)) => ("Done", pal!(good)),
                                                Some(Err(_)) if t.lock.is_some() => ("Locked", pal!(folder)),
                                                Some(Err(_)) => ("Failed", pal!(bad)),
                                                None if !t.include => ("Skipped", pal!(gray)),
                                                None if t.lock.is_some() => ("Locked", pal!(folder)),
                                                None if busy => ("Queued", pal!(accent)),
                                                None
                                                    if t.web
                                                        .as_ref()
                                                        .is_some_and(|w| w.found.is_some()) =>
                                                {
                                                    ("Located", pal!(good))
                                                }
                                                None => ("Ready", pal!(accent)),
                                            };
                                            (s.to_string(), c)
                                        };
                                        ui.painter().text(
                                            pos2(x + 4., rect.center().y),
                                            Align2::LEFT_CENTER,
                                            status,
                                            FontId::proportional(12.),
                                            color,
                                        );
                                        let status_resp = if let Some(ph) = &t.phase {
                                            status_resp.on_hover_text(ph)
                                        } else if let Some(Err(e)) = &t.result {
                                            status_resp.on_hover_text(e)
                                        } else if let (Some(lock), true) = (&t.lock, t.result.is_none()) {
                                            status_resp.on_hover_text(format!(
                                                "Copy-protected ({}). Key ID: {}.\n{}",
                                                if lock.fairplay() { "Apple FairPlay" } else { "DRM" },
                                                lock.kid_label(),
                                                if lock.fairplay() {
                                                    "FairPlay is too old for the built-in engine - importing the song by its service link works."
                                                } else {
                                                    "Click to paste the key under File - Decryption keys."
                                                }
                                            ))
                                        } else if matches!(t.result, Some(Ok(_))) && t.preview {
                                            status_resp.on_hover_text(
                                                "Only a short official preview could be saved - no full copy answered. Click Retry failed to look again.",
                                            )
                                        } else if matches!(t.result, Some(Ok(_))) {
                                            status_resp.on_hover_text(
                                                "Click to play it, with the rest of the folder queued after it",
                                            )
                                        } else if let Some(f) =
                                            t.web.as_ref().and_then(|w| w.found.as_ref())
                                        {
                                            status_resp.on_hover_text(format!(
                                                "Full copy found in {}: {}.\nDownload & convert saves it from there.",
                                                f.via, f.title
                                            ))
                                        } else if let Some(n) = &t.locate_note {
                                            status_resp.on_hover_text(format!(
                                                "No full copy found: {n}\nDownload & convert still searches for every song."
                                            ))
                                        } else {
                                            status_resp
                                        };
                                        if status_resp.clicked() {
                                            if let Some(Ok(p)) = &t.result {
                                                play = Some(p.clone());
                                            } else if t.lock.is_some() {
                                                key_click = true;
                                            }
                                        }
                                        let failed = matches!(t.result, Some(Err(_)));
                                        let retry_rect = if failed {
                                            Some(Rect::from_center_size(
                                                pos2(rect.right() - 46., rect.center().y),
                                                vec2(24., 24.),
                                            ))
                                        } else {
                                            None
                                        };
                                        let retry_resp = retry_rect.map(|r| {
                                            ui.interact(r, ui.id().with(("retry", i)), Sense::click())
                                        });
                                        if let Some(rr) = &retry_resp {
                                            if rr.hovered() && !busy {
                                                ui.painter().circle_filled(
                                                    rr.rect.center(),
                                                    10.,
                                                    Color32::from_rgb(232, 245, 238),
                                                );
                                            }
                                            ui.painter().text(
                                                rr.rect.center(),
                                                Align2::CENTER_CENTER,
                                                "↻",
                                                FontId::proportional(14.),
                                                if rr.hovered() && !busy { pal!(ink) } else { pal!(accent) },
                                            );
                                        }
                                        let retry_resp = retry_resp
                                            .map(|r| r.on_hover_text("Try this song again"));
                                        let del = Rect::from_center_size(
                                            pos2(rect.right() - 18., rect.center().y),
                                            vec2(24., 24.),
                                        );
                                        let del_resp = ui.interact(
                                            del,
                                            ui.id().with(("remove", i)),
                                            Sense::click(),
                                        );
                                        if del_resp.hovered() && !busy {
                                            ui.painter().circle_filled(
                                                del.center(),
                                                10.,
                                                Color32::from_rgb(253, 232, 235),
                                            );
                                        }
                                        ui.painter().text(
                                            del.center(),
                                            Align2::CENTER_CENTER,
                                            "-",
                                            FontId::proportional(14.),
                                            if del_resp.hovered() && !busy { pal!(bad) } else { pal!(gray) },
                                        );
                                        let del_resp =
                                            del_resp.on_hover_text("Remove from the queue");
                                        if cb_resp.clicked() {
                                            toggle = Some(i);
                                        } else if resp.clicked() {
                                            select = Some(i);
                                        }
                                        if let Some(rr) = &retry_resp {
                                            if rr.clicked() && !busy {
                                                retry_row = Some(i);
                                            }
                                        }
                                        if del_resp.clicked() && !busy {
                                            remove = Some(i);
                                        }
                                    }
                                                            if shown == 0 {
                                        ui.add_space(70.);
                                        ui.vertical_centered(|ui| {
                                            ui.label(
                                                RichText::new("Nothing matches your search.")
                                                    .size(14.)
                                                    .color(pal!(gray)),
                                            );
                                        });
                                    }
                                });
                        });
                    if let Some(i) = toggle {
                        if let Some(t) = self.files.get_mut(i) {
                            t.include = !t.include;
                        }
                    }
                    if let Some(i) = select {
                        self.current = Some(i);
                    }
                    if let Some(i) = retry_row {
                        self.retry_one(i);
                    }
                    if let Some(i) = remove {
                        self.files.remove(i);
                        self.current = match self.current {
                            Some(cur) if cur == i => None,
                            Some(cur) if cur > i => Some(cur - 1),
                            other => other,
                        };
                        self.converting = match self.converting {
                            Some(cur) if cur == i => None,
                            Some(cur) if cur > i => Some(cur - 1),
                            other => other,
                        };
                                }
                    if let Some(p) = play {
                        play_song(&self.files, &p);
                    }
                    if key_click {
                        self.key_dialog = Some(KeyDialog {
                            text: fs::read_to_string(drm::keys_path()).unwrap_or_default(),
                            error: None,
                            saved: false,
                        });
                    }
                }
            });

        let ready = self
            .files
            .iter()
            .filter(|t| t.include && !matches!(t.result, Some(Ok(_))))
            .count();
        let done = self
            .files
            .iter()
            .filter(|t| matches!(t.result, Some(Ok(_))))
            .count();
        let total = self.files.len();

        let mut fold_toggle = false;
        let mut run_click = false;
        let mut open_send = false;
        TopBottomPanel::bottom("output")
            .exact_height(if self.output_open { 244. } else { 56. })
            .frame(
                Frame::new()
                    .fill(pal!(paper))
                    .inner_margin(Margin::symmetric(16, 10))
                    .stroke(Stroke::new(1_f32, pal!(border))),
            )
            .show(c, |ui| {
                ui.horizontal(|ui| {
                    let (arrow_rect, arrow) =
                        ui.allocate_exact_size(vec2(14., 16.), Sense::click());
                    let c0 = arrow_rect.center();
                    let stroke = Stroke::new(1.4_f32, pal!(gray));
                    if self.output_open {
                        ui.painter()
                            .line_segment([c0 + vec2(-3.5, -2.), c0 + vec2(0., 2.)], stroke);
                        ui.painter()
                            .line_segment([c0 + vec2(0., 2.), c0 + vec2(3.5, -2.)], stroke);
                    } else {
                        ui.painter()
                            .line_segment([c0 + vec2(-2., -3.5), c0 + vec2(2., 0.)], stroke);
                        ui.painter()
                            .line_segment([c0 + vec2(2., 0.), c0 + vec2(-2., 3.5)], stroke);
                    }
                    if arrow
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(if self.output_open {
                            "Fold the output settings away"
                        } else {
                            "Show the output settings"
                        })
                        .clicked()
                    {
                        fold_toggle = true;
                    }
                    if ui
                        .add(
                            Label::new(RichText::new("OUTPUT SETTINGS").size(10.5).strong().color(pal!(gray)))
                                .sense(Sense::click()),
                        )
                        .on_hover_text(if self.output_open {
                            "Fold the output settings away"
                        } else {
                            "Show the output settings"
                        })
                        .clicked()
                    {
                        fold_toggle = true;
                    }
                    if !self.output_open {
                        ui.add_space(6.);
                        ui.label(
                            RichText::new(format!(
                                "{}  ·  {}",
                                FORM[self.fmt],
                                quality_name(self.fmt, self.quality)
                            ))
                            .size(12.5)
                            .color(pal!(ink)),
                        );
                        ui.label(RichText::new("·").size(12.5).color(pal!(gray)));
                        let path = self.folder.to_string_lossy().into_owned();
                        ui.add(
                            Label::new(RichText::new(short_path(&path, 44)).size(12.5).color(pal!(gray)))
                                .truncate(),
                        )
                        .on_hover_text(path);
                        ui.add_space(10.);
                        ui.label(
                            RichText::new(format!("{ready} ready  ·  {done} converted"))
                                .size(12.)
                                .color(pal!(gray)),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !self.output_open {
                            let locating = self.locate_rx.is_some();
                            let can = ready > 0 && !busy && !locating;
                            let button = ui.add_enabled(
                                    can,
                                    Button::new(
                                        RichText::new(if locating {
                                            "Locating…"
                                        } else if busy {
                                            "Working…"
                                        } else {
                                            "Download & convert"
                                        })
                                        .size(13.5)
                                        .strong()
                                        .color(pal!(on_accent)),
                                    )
                                    .fill(if can {
                                        pal!(accent)
                                    } else {
                                        Color32::from_rgb(190, 200, 216)
                                    })
                                    .corner_radius(7)
                                    .min_size(vec2(176., 32.)),
                                );
                            if button.clicked() {
                                run_click = true;
                            }
                            if done > 0 && small_link(ui, &format!("Send {done} finished…")) {
                                open_send = true;
                            }
                        }
                    });
                });
                if self.output_open {
                ui.horizontal_top(|ui| {
                    let total_w = ui.available_width();
                    // Settle the right column first: it holds the button, and
                    // the button must never be wider than the column. Left as a
                    // share of the card, the menu could end up wider and the
                    // button then grew out over it.
                    // The settings grid needs this much before anything else
                    // is placed; the right column gets what is left over (a
                    // share would leave the grid short and the row would spill
                    // out of the card).
                    // 24 covers the spacer, divider and spacer between the
                    // two columns.
                    const GAP: f32 = 24.;
                    const GRID_W: f32 = 522.;
                    let right_w = (total_w - GRID_W - GAP).clamp(110., 200.);
                    let left_w = (total_w - right_w - GAP).max(200.);
                    ui.allocate_ui_with_layout(
                        vec2(left_w, ui.available_height()),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            ui.add_enabled_ui(!busy, |ui| {
                                Grid::new("output-grid")
                                    .num_columns(4)
                                    .spacing(vec2(10., 6.))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new("Format").size(13.).color(pal!(ink)));
                                        ComboBox::from_id_salt("format").width(84.).show_index(
                                            ui,
                                            &mut self.fmt,
                                            FORM.len(),
                                            |i| FORM[i],
                                        );
                                        ui.label(
                                            RichText::new(if matches!(self.fmt, 0 | 3) {
                                                "Bitrate"
                                            } else {
                                                "Quality"
                                            })
                                            .size(13.)
                                            .color(pal!(ink)),
                                        );
                                        if matches!(self.fmt, 0 | 3) {
                                            ComboBox::from_id_salt("rate").width(84.).show_index(
                                                ui,
                                                &mut self.quality,
                                                4,
                                                |i| {
                                                    [
                                                        "128 kbps", "192 kbps", "256 kbps",
                                                        "320 kbps",
                                                    ][i]
                                                },
                                            );
                                        } else {
                                            ui.label(
                                                RichText::new(quality_name(self.fmt, self.quality))
                                                    .size(13.)
                                                    .color(pal!(gray)),
                                            );
                                        }
                                        ui.end_row();

                                        ui.label(RichText::new("Folders").size(13.).color(pal!(ink)));
                                        ui.horizontal(|ui| {
                                            let mut separate = self.playlist_folders;
                                            if ui
                                                .checkbox(
                                                    &mut separate,
                                                    RichText::new("One subfolder each")
                                                        .size(13.),
                                                )
                                                .on_hover_text(
                                                    "Each playlist is saved in its own subfolder inside the output folder. Turned off, every song goes straight into the output folder. Single songs always use the output folder.",
                                                )
                                                .changed()
                                            {
                                                self.playlist_folders = separate;
                                                save_settings(
                                                    &self.services,
                                                    self.services_open,
                                                    self.output_open,
                                                    separate,
                                                    self.dark,
                                                    &side_order_keys(&self.side),
                                                    &self.updates_from,
                                                    self.updates_check,
                                                );
                                            }
                                            });
                                        ui.label(RichText::new("Single songs").size(13.).color(pal!(ink)));
                                        ui.label(
                                            RichText::new("Always the output folder")
                                                .size(13.)
                                                .color(pal!(gray)),
                                        );
                                        ui.end_row();

                                        ui.label(RichText::new("Filename").size(13.).color(pal!(ink)));
                                        ui.label(
                                            RichText::new("Artist - song title")
                                                .size(13.)
                                                .color(pal!(gray)),
                                        );
                                        ui.label(RichText::new("Codec").size(13.).color(pal!(ink)));
                                        ui.label(
                                            RichText::new(codec_name(self.fmt)).size(13.).color(pal!(gray)),
                                        );
                                        ui.end_row();

                                        ui.label(RichText::new("Output folder").size(13.).color(pal!(ink)));
                                        ui.horizontal(|ui| {
                                            let path = self.folder.to_string_lossy().into_owned();
                                            // The path is the widest thing in
                                            // the grid: keep it short so the
                                            // row still fits a small window.
                                            ui.add(
                                                Label::new(
                                                    RichText::new(short_path(&path, 14))
                                                        .size(12.5)
                                                        .color(pal!(gray)),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(path);
                                            if ui.small_button("Set…").clicked() {
                                                open_folder = true;
                                            }
                                            if ui.small_button("Open").clicked() {
                                                if fs::create_dir_all(&self.folder).is_ok() {
                                                    open(&self.folder);
                                                }
                                            }
                                        });
                                        ui.label(RichText::new("Extension").size(13.).color(pal!(ink)));
                                        ui.label(
                                            RichText::new(format!(
                                                ".{}",
                                                FORM[self.fmt].to_lowercase()
                                            ))
                                            .size(13.)
                                            .color(pal!(gray)),
                                        );
                                        ui.end_row();

                                        ui.label(RichText::new("Result files").size(13.).color(pal!(ink)));
                                        ui.label(
                                            RichText::new(format!(
                                                "{ready} ready  ·  {done} converted"
                                            ))
                                            .size(13.)
                                            .color(pal!(gray)),
                                        );
                                        ui.label(RichText::new("Sample rate").size(13.).color(pal!(ink)));
                                        ui.label(
                                            RichText::new("Same as source").size(13.).color(pal!(gray)),
                                        );
                                        ui.end_row();
                                    });
                            });
                            ui.add_space(3.);
                            // One long sentence: it must wrap inside the
                            // column, otherwise it pushes the row wider than
                            // the card and the button lands outside it.
                            ui.add(
                                Label::new(
                                    RichText::new(
                                        "Downloads linked playlists and converts audio you own. Songs are located in the open catalogues and matched to the best full copy; protected files are unlocked with a saved key. Saved songs keep their title, artist, album and cover art - and can be sent straight to an iPod or player below.",
                                    )
                                    .size(11.5)
                                    .color(pal!(gray)),
                                )
                                .wrap(),
                            );
                        },
                    );
                    ui.add_space(10.);
                    let (sep, _) =
                        ui.allocate_exact_size(vec2(1., ui.available_height()), Sense::hover());
                    ui.painter().rect_filled(sep, 0, pal!(border));
                    ui.add_space(10.);
                    ui.allocate_ui_with_layout(
                        vec2(right_w, ui.available_height()),
                        Layout::top_down(Align::RIGHT),
                        |ui| {
                            ui.label(
                                RichText::new("READY TO CONVERT")
                                    .size(10.5)
                                    .strong()
                                    .color(pal!(gray)),
                            );
                            ui.label(
                                RichText::new(format!("{ready} of {total} files selected"))
                                    .size(13.)
                                    .color(pal!(ink)),
                            );
                            ui.add_space(4.);
                            ui.label(
                                RichText::new(format!(
                                    "{}  ·  {}",
                                    FORM[self.fmt],
                                    quality_name(self.fmt, self.quality)
                                ))
                                .size(12.)
                                .color(pal!(gray)),
                            );
                            ui.add_space(10.);
                            let locating = self.locate_rx.is_some();
                            let can = ready > 0 && !busy && !locating;
                            let fill = if can {
                                pal!(accent)
                            } else {
                                Color32::from_rgb(190, 200, 216)
                            };
                            let out_button = ui.add_enabled(
                                    can,
                                    Button::new(
                                        RichText::new(if locating {
                                            "Locating…"
                                        } else if busy {
                                            "Working…"
                                        } else {
                                            "Download & convert"
                                        })
                                        .size(14.5)
                                        .strong()
                                        .color(pal!(on_accent)),
                                    )
                                    .fill(fill)
                                    .corner_radius(7)
                                    // Wrapping lets the label take two lines,
                                    // so the button stays inside this column
                                    // instead of growing left into the menu.
                                    .wrap()
                                    .min_size(vec2(76., 34.)),
                                );
                            if out_button.clicked() {
                                self.run();
                            }
                        },
                    );
                });
            }
            });

        if fold_toggle {
            self.output_open = !self.output_open;
            save_settings(&self.services, self.services_open, self.output_open, self.playlist_folders, self.dark, &side_order_keys(&self.side), &self.updates_from, self.updates_check);
        }
        if run_click && !busy && self.locate_rx.is_none() {
            self.notice = None;
            self.run();
        }
        if open_send {
            open_device = true;
        }

        if locate_click && !busy {
            self.notice = None;
            self.locate_all();
        }
        if retry_failed && !busy {
            self.notice = None;
            let failed: Vec<usize> = self
                .files
                .iter()
                .enumerate()
                .filter(|(_, t)| matches!(t.result, Some(Err(_))))
                .map(|(i, _)| i)
                .collect();
            if !failed.is_empty() {
                self.run();
            }
        }
        match other_action {
            Some("video") => self.open_video(),
            Some("folder") => open_folder = true,
            Some("clear") => clear_queue = true,
            _ => {}
        }
        if clear_queue && !busy {
            self.files.clear();
            self.current = None;
            self.converting = None;
            self.notice = None;
        }
        if remove_finished && !busy {
            self.files.retain(|t| !matches!(t.result, Some(Ok(_))));
            self.current = None;
            self.converting = None;
        }
        if dark_toggle {
            self.dark = !self.dark;
            set_palette(if self.dark { DARK } else { LIGHT });
            apply_style(c);
            save_settings(
                &self.services,
                self.services_open,
                self.output_open,
                self.playlist_folders,
                self.dark,
                &side_order_keys(&self.side),
                &self.updates_from,
                self.updates_check,
            );
        }
        if close_app {
            c.send_viewport_cmd(ViewportCommand::Close);
        }

        if check_update {
            self.open_updates();
        }
        if uninstall_now {
            // Removing is the setup program's job: it knows where everything
            // it put down is, and the program cannot delete itself.
            let setup = update::installed_setup();
            if setup.is_file() {
                let _ = Command::new(setup).arg("--uninstall").spawn();
                c.send_viewport_cmd(ViewportCommand::Close);
            } else {
                // No setup program beside it (an update replaced the folder
                // without one), so do the removal here instead of giving up.
                std::thread::spawn(|| {
                    let _ = update::uninstall();
                });
                c.send_viewport_cmd(ViewportCommand::Close);
            }
        }

        if open_files && self.picker.is_none() && self.playlist_dialog.is_none() && !busy {
            self.open_picker(PickMode::Files);
        } else if open_folder && self.picker.is_none() && self.playlist_dialog.is_none() {
            self.open_picker(PickMode::Folder);
        } else if open_playlist && self.picker.is_none() && self.playlist_dialog.is_none() {
            self.playlist_dialog = Some(PlaylistDialog::default());
        } else if open_transfer
            && self.picker.is_none()
            && self.playlist_dialog.is_none()
            && self.transfer_dialog.is_none()
        {
            self.transfer_dialog = Some(TransferDialog::default());
        } else if open_device
            && self.picker.is_none()
            && self.playlist_dialog.is_none()
            && self.transfer_dialog.is_none()
            && self.device_dialog.is_none()
        {
            self.device_dialog = Some(DeviceDialog::default());
        }
        if self.picker.is_some() {
            let mut outcome = PickOutcome::None;
            if let Some(p) = self.picker.as_mut() {
                outcome = show_picker_modal(c, p);
            }
            match outcome {
                PickOutcome::None => {}
                PickOutcome::Cancel => {
                    self.device_pick = false;
                    self.picker = None;
                }
                PickOutcome::Files(paths, dir) => {
                    self.last_dir = dir;
                    self.add(paths);
                    self.picker = None;
                }
                PickOutcome::Folder(path) => {
                    if self.device_pick {
                        self.device_pick = false;
                        if let Some(d) = self.device_dialog.as_mut() {
                            d.manual = Some(path.clone());
                            d.devices.retain(|x| x.root != path);
                            d.devices.insert(0, device::manual(&path));
                            d.sel = 0;
                            d.status = None;
                        }
                    } else {
                        self.folder = path;
                    }
                    self.picker = None;
                }
                PickOutcome::Playlist(path) => {
                    self.picker = None;
                    if let Some(dir) = path.parent() {
                        self.last_dir = dir.to_path_buf();
                    }
                    self.import_playlist(path);
                }
            }
        }
        if !self.mixes.is_empty() {
            let mut choice=None;
            let mut cancel=false;
            let modal=Modal::new(Id::new("spotify_lists")).show(c,|ui|{
                ui.set_width(420.);
                ui.heading("Choose a Spotify playlist");
                ui.label("Match titles to audio files already in the queue.");
                if self.files.is_empty() {
                    if ui.button("Add audio files first").clicked() {
                        cancel=true;
                        self.open_picker(PickMode::Files);
                    }
                } else {
                    ScrollArea::vertical().max_height(310.).show(ui,|ui|{
                        for (i,(name,csv)) in self.mixes.iter().enumerate() {
                            if ui.button(format!("{}  ({} songs)",name,csv.lines().count()-1)).clicked(){choice=Some(i);}
                        }
                    });
                }
                cancel |= ui.button("Cancel").clicked();
            });
            if let Some(i)=choice {
                let result=exports::apply(&self.mixes[i].1,&mut self.files);
                if result.is_ok() {
                    let folder = web::sanitize(&self.mixes[i].0);
                    for t in self.files.iter_mut().filter(|t| t.include) {
                        t.dest = Some(folder.clone());
                    }
                }
                self.notice=Some(Notice{kind:if result.is_ok(){NoticeKind::Good}else{NoticeKind::Bad},text:result.unwrap_or_else(|e|e),retry:false});
                self.past=false;
                self.failures = false;
                self.query.clear();
                self.current=self.files.iter().position(|t|t.include);
                cancel=true;
            }
            if cancel || modal.should_close(){self.mixes.clear();}
        }
        if self.playlist_dialog.is_some() {
            let mut action = PlaylistAction::None;
            let import_view = self.import_state.clone();
            if let Some(dialog) = self.playlist_dialog.as_mut() {
                action = show_playlist_dialog(c, dialog, !self.files.is_empty(), import_view.as_ref());
            }
            match action {
                PlaylistAction::None => {}
                PlaylistAction::Close => self.playlist_dialog = None,
                PlaylistAction::AddAudio | PlaylistAction::Review => {
                    self.playlist_dialog = None;
                    self.past = false;
                    self.failures = false;
                    self.query.clear();
                    if matches!(action, PlaylistAction::AddAudio) {
                        self.open_picker(PickMode::Files);
                    }
                }
                PlaylistAction::ChooseFile => {
                    self.playlist_dialog = None;
                    if self.picker.is_none() {
                        self.open_picker(PickMode::Playlist);
                    }
                }
                PlaylistAction::Import(url) => self.start_import(url, false, false),
            }
        }
        if self.song_dialog.is_some() {
            let mut action = SongAction::None;
            let import_view = self.import_state.clone();
            let adding = self.add_target.is_some();
            if let Some(dialog) = self.song_dialog.as_mut() {
                action = show_song_dialog(c, dialog, import_view.as_ref(), adding);
            }
            match action {
                SongAction::None => {}
                SongAction::Close => {
                    self.song_dialog = None;
                    self.add_target = None;
                    if self
                        .import_state
                        .as_ref()
                        .is_some_and(|s| s.single && !s.running)
                    {
                        self.import_state = None;
                    }
                }
                SongAction::Import(text) => self.start_import(text, true, false),
                SongAction::ImportVideo(text) => self.start_import(text, true, true),
            }
        }
        if self.transfer_dialog.is_some() {
            let mut action = TransferAction::None;
            let state = self.transfer_state.clone();
            if let Some(dialog) = self.transfer_dialog.as_mut() {
                action = show_transfer_dialog(c, dialog, state.as_ref());
            }
            match action {
                TransferAction::None => {}
                TransferAction::Close => self.transfer_dialog = None,
                TransferAction::Go(url) => {
                    let target = self
                        .transfer_dialog
                        .as_ref()
                        .map(|d| d.target)
                        .unwrap_or(0);
                    self.start_transfer(url, target);
                }
            }
        }
        if self.device_dialog.is_some() {
            let previews = self
                .device_dialog
                .as_ref()
                .map(|d| d.previews)
                .unwrap_or(false);
            let paths: Vec<PathBuf> = self
                .files
                .iter()
                .filter(|t| t.include && matches!(t.result, Some(Ok(_))))
                .filter(|t| previews || !t.preview)
                .filter_map(|t| match &t.result {
                    Some(Ok(p)) => Some(p.clone()),
                    _ => None,
                })
                .collect();
            let bytes = device::total_bytes(&paths);
            let preview_count = self
                .files
                .iter()
                .filter(|t| t.include && t.preview && matches!(t.result, Some(Ok(_))))
                .count();
            let mut action = DeviceAction::None;
            if let Some(d) = self.device_dialog.as_mut() {
                action = show_device_dialog(c, d, paths.len(), bytes, preview_count);
            }
            match action {
                DeviceAction::None => {}
                DeviceAction::Close => self.device_dialog = None,
                DeviceAction::ChooseFolder => {
                    self.device_pick = true;
                    self.open_picker(PickMode::Folder);
                }
                DeviceAction::Send => {
                    if let Some(dev) = self
                        .device_dialog
                        .as_ref()
                        .and_then(|d| d.devices.get(d.sel))
                        .cloned()
                    {
                        self.start_send(paths, dev.root, dev.kind, dev.name);
                    }
                }
            }
        }
        if self.key_dialog.is_some() {
            let locked: Vec<(String, String)> = self
                .files
                .iter()
                .filter_map(|t| {
                    let lock = t.lock.as_ref()?;
                    Some((t.display_name(), lock.kid_label()))
                })
                .collect();
            let mut action = KeyAction::None;
            let key_count = self.keys.len();
            if let Some(dialog) = self.key_dialog.as_mut() {
                action = show_key_dialog(c, dialog, &locked, key_count);
            }
            match action {
                KeyAction::None => {}
                KeyAction::Close => self.key_dialog = None,
                KeyAction::Save => {
                    let text = self
                        .key_dialog
                        .as_ref()
                        .map(|d| d.text.clone())
                        .unwrap_or_default();
                    let (keys, problems) = drm::Keys::parse(&text);
                    let result = if problems.is_empty() {
                        drm::save_keys(&text).map(|keys| (keys, problems))
                    } else {
                        Ok((keys, problems))
                    };
                    match result {
                        Ok((keys, problems)) => {
                            self.keys = keys;
                            if let Some(dialog) = self.key_dialog.as_mut() {
                                dialog.saved = problems.is_empty();
                                dialog.error = problems.first().cloned();
                            }
                        }
                        Err(e) => {
                            if let Some(dialog) = self.key_dialog.as_mut() {
                                dialog.error = Some(e);
                                dialog.saved = false;
                            }
                        }
                    }
                }
            }
        }
        if self.update_swap.is_some() {
            let (_setup, base) = self.update_swap.take().unwrap();
            if let Some(dlg) = self.updates.as_mut() {
                dlg.swapping = true;
            }
            // The staged download is the file just fetched; it is looked up in
            // the download folder again rather than carried around.
            let done = update::take_staged(&base).and_then(|file| update::swap_in(&file));
            match done {
                Ok(()) => c.send_viewport_cmd(ViewportCommand::Close),
                Err(e) => {
                    if let Some(dlg) = self.updates.as_mut() {
                        dlg.swapping = false;
                        dlg.status = Some((false, e));
                    }
                }
            }
        }
        if self.updates.is_some() {
            let mut dlg = self.updates.take().unwrap_or_default();
            let action = show_updates(c, &mut dlg, &mut self.updates_from);
            if action & 1 != 0 {
                self.updates = Some(dlg);
                self.look_for_update();
                // `look_for_update` wants the window to be open, and it is.
            } else {
                self.updates = if action & 4 != 0 { None } else { Some(dlg) };
            }
            if action & 2 != 0 {
                self.start_update();
            }
        }
        if self.about {
            let mut close = false;
            let modal = Modal::new(Id::new("soundloom-about"))
                .backdrop_color(Color32::from_black_alpha(120))
                .frame(
                    Frame::new()
                        .fill(pal!(paper))
                        .inner_margin(22)
                        .corner_radius(12)
                        .stroke(Stroke::new(1_f32, pal!(border))),
                )
                .show(c, |ui| {
                    ui.set_width(430.);
                    ui.horizontal(|ui| {
                        logo_art(ui, self.logo.as_ref(), 58.);
                        ui.add_space(10.);
                        ui.vertical(|ui| {
                            ui.add_space(4.);
                            ui.label(RichText::new("Soundloop").size(24.).strong().color(pal!(ink)));
                            ui.label(
                                RichText::new(format!("Audio converter for {OS_NAME}"))
                                    .size(13.)
                                    .color(pal!(gray)),
                            );
                        });
                    });
                    ui.add_space(12.);
                    ui.label(
                        RichText::new(
                            "Soundloop imports playlists from any major music service link, downloads each song from the best available source - keeping its title, artist, album and cover art - and converts it to MP3, FLAC, WAV, M4A, OGG or AIFF. It transfers playlists between services by re-finding every song there, sends finished songs straight to an iPod or any other player, and it also converts audio files you already own.",
                        )
                        .size(13.)
                        .color(pal!(ink)),
                    );
                    ui.add_space(8.);
                    ui.label(
                        RichText::new(
                            "Copy-protected songs come in as Locked rows. Soundloop unlocks DRM songs with the key you paste under File - Decryption keys; Apple FairPlay files (.m4p) and songs with no key are matched to the best available copy instead.",
                        )
                        .size(12.5)
                        .color(pal!(gray)),
                    );
                    ui.add_space(6.);
                    ui.label(
                        RichText::new(
                            "A song that still can't be saved falls back to the next source and, as a last resort, to a short official preview. Failed songs are remembered under Failed songs so you can try them again, even after a restart - and a pasted playlist link only brings in songs that are not converted yet.",
                        )
                        .size(12.5)
                        .color(pal!(gray)),
                    );
                    ui.add_space(6.);
                    ui.label(
                        RichText::new(
                            "The sidebar lists only the services you tick under Add services, and that section stays folded away.",
                        )
                        .size(12.5)
                        .color(pal!(gray)),
                    );
                    ui.add_space(16.);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_sized(
                                [96., 34.],
                                Button::new(
                                    RichText::new("Close")
                                        .size(14.)
                                        .strong()
                                        .color(pal!(on_accent)),
                                )
                                .fill(pal!(accent))
                                .corner_radius(7),
                            )
                            .clicked()
                        {
                            close = true;
                        }
                    });
                });
            if close || modal.should_close() {
                self.about = false;
            }
        }
        if self.update_rx.is_some() {
            if let Some(rx) = self.update_rx.as_ref() {
                if let Ok((ok, text)) = rx.try_recv() {
                    self.update_rx = None;
                    if self.looking_silent || self.updates.is_none() {
                        // A quiet look: answer in a notice, or in the bar above
                        // the queue for a version that is actually newer.
                        self.looking_silent = false;
                        self.updates_checking = false;
                        let m = if ok { update::parse_manifest(&text) } else { None };
                        let newer = m
                            .as_ref()
                            .is_some_and(|m| update::is_newer(&m.version, update::VERSION));
                        self.update_found = if newer { m.clone() } else { None };
                        if !newer {
                            self.notice = Some(match (ok, &m) {
                                (true, Some(_)) => Notice {
                                    kind: NoticeKind::Good,
                                    text: "This is the newest version.".into(),
                                    retry: false,
                                },
                                _ => Notice {
                                    kind: NoticeKind::Bad,
                                    text: "No update could be read from that place.".into(),
                                    retry: false,
                                },
                            });
                        }
                    } else if let Some(dlg) = self.updates.as_mut() {
                        dlg.looking = false;
                        if !ok {
                            dlg.swapping = false;
                            dlg.status = Some((false, text));
                        } else if let Some(m) = update::parse_manifest(&text) {
                            dlg.found = Some(m);
                        } else if let Some(want) = self.update_want.take() {
                            // A staged download answers with an empty line.
                            dlg.status = None;
                            self.update_swap = Some(want);
                        }
                    }
                }
            }
        }
        if self.services_draft.is_some() {
            let mut draft = self.services_draft.take().unwrap_or_default();
            let mut action: u8 = 0;
            let mut tick_all = false;
            let mut tick_none = false;
            let modal = Modal::new(Id::new("services-settings"))
                .backdrop_color(Color32::from_black_alpha(120))
                .frame(
                    Frame::new()
                        .fill(pal!(paper))
                        .inner_margin(22)
                        .corner_radius(12)
                        .stroke(Stroke::new(1_f32, pal!(border))),
                )
                .show(c, |ui| {
                    ui.set_width(440.);
                    ui.label(RichText::new("Your music services").size(21.).strong().color(pal!(ink)));
                    ui.label(
                        RichText::new(
                            "Tick the services you use. Only these show in the sidebar, and the section stays folded away until you open it.",
                        )
                        .size(12.5)
                        .color(pal!(gray)),
                    );
                    ui.add_space(10.);
                    ui.horizontal(|ui| {
                        if small_link(ui, "Tick all") {
                            tick_all = true;
                        }
                        if small_link(ui, "Tick none") {
                            tick_none = true;
                        }
                    });
                    ui.add_space(6.);
                    Frame::new()
                        .fill(pal!(well))
                        .stroke(Stroke::new(1_f32, pal!(border)))
                        .corner_radius(8)
                        .inner_margin(Margin::symmetric(12, 10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            Grid::new("services-grid")
                                .num_columns(2)
                                .spacing(vec2(14., 8.))
                                .show(ui, |ui| {
                                    for (n, service) in SERVICES.iter().enumerate() {
                                        let mut on = draft.contains(service.id);
                                        if ui
                                            .checkbox(&mut on, RichText::new(service.label).size(13.5))
                                            .changed()
                                        {
                                            if on {
                                                draft.insert(service.id);
                                            } else {
                                                draft.remove(service.id);
                                            }
                                        }
                                        if n % 2 == 1 {
                                            ui.end_row();
                                        }
                                    }
                                });
                        });
                    ui.add_space(6.);
                    ui.label(
                        RichText::new(
                            "Pasting any service's link still works, even when its name isn't listed.",
                        )
                        .size(11.5)
                        .color(pal!(gray)),
                    );
                    ui.add_space(14.);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_sized(
                                [92., 34.],
                                Button::new(
                                    RichText::new("Save")
                                        .size(14.)
                                        .strong()
                                        .color(pal!(on_accent)),
                                )
                                .fill(pal!(accent))
                                .corner_radius(7),
                            )
                            .clicked()
                        {
                            action = 1;
                        }
                        if ui
                            .add_sized(
                                [92., 34.],
                                Button::new(RichText::new("Cancel").size(14.).color(pal!(ink)))
                                    .fill(pal!(soft))
                                    .corner_radius(7),
                            )
                            .clicked()
                        {
                            action = 2;
                        }
                    });
                });
            if tick_all {
                draft = SERVICES.iter().map(|s| s.id).collect();
            }
            if tick_none {
                draft.clear();
            }
            if action == 1 {
                self.services = draft;
                self.services_open = true;
                save_settings(&self.services, true, self.output_open, self.playlist_folders, self.dark, &side_order_keys(&self.side), &self.updates_from, self.updates_check);
            } else if action == 0 && !modal.should_close() {
                self.services_draft = Some(draft);
            }
        }
    }
}
impl Studio {
    /// The plain-language guide to the whole path: services, import, source
    /// order, checks, conversion, and the honest limits.
    /// Settings: the arrangement of the sidebar and the guide, moved here out
    /// of the sidebar so the library stays short.
    fn settings_screen(&mut self, ui: &mut Ui) {
        let mut order = self.side.clone();
        let mut close = false;
        let open_output = false;
        let mut clear_memory = false;
        let mut open_keys = false;
        let mut forget = false;
        let mut updates = self.updates_from.clone();
        let mut auto_check = self.updates_check;
        let mut check_now = false;
        let mut save_now = false;
        ScrollArea::vertical()
            .id_salt("settings")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("SETTINGS").size(10.5).strong().color(pal!(accent)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                Button::new(
                                    RichText::new("\u{2190}  Back").size(12.5).color(pal!(accent)),
                                )
                                    .frame(false)
                                    .fill(Color32::TRANSPARENT),
                            )
                            .clicked()
                        {
                            close = true;
                        }
                    });
                });
                ui.add_space(3.);
                ui.label(
                    RichText::new("Order of the sidebar buttons")
                        .size(13.5)
                        .strong()
                        .color(pal!(ink)),
                );
                ui.label(
                    RichText::new("Drag a PLAYLISTS button in the sidebar to move it; the order is kept.")
                        .size(12.)
                        .color(pal!(gray)),
                );
                if ui
                    .add(Button::new("Put the sidebar back in its usual order").frame(false))
                    .clicked()
                {
                    order = SIDE_ORDER.to_vec();
                }
                ui.add_space(14.);
                ui.label(RichText::new("Updates").size(19.).strong().color(pal!(ink)));
                ui.add_space(2.);
                ui.label(
                    RichText::new("Where to look for a newer version. It is filled in with the release repository (owner/name); a shared folder or another web address also works.")
                        .size(12.5)
                        .color(pal!(gray)),
                );
                ui.add_space(6.);
                ui.add(
                    TextEdit::singleline(&mut updates)
                        .hint_text("owner/name, or \\\\server\\share\\soundloop")
                        .desired_width(320.),
                );
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !updates.trim().is_empty() && !self.updates_checking,
                            Button::new("Check now"),
                        )
                        .clicked()
                    {
                        check_now = true;
                    }
                    if ui
                        .checkbox(&mut auto_check, "Look for updates when Soundloop starts")
                        .changed()
                    {
                        save_now = true;
                    }
                });
                if self.updates_checking {
                    ui.label(RichText::new("Looking\u{2026}").size(12.).color(pal!(gray)));
                }
                ui.add_space(14.);
                ui.label(RichText::new("The library").size(19.).strong().color(pal!(ink)));
                ui.add_space(6.);
                ui.horizontal(|ui| {
                    if ui.button("Decryption keys…").clicked() {
                        open_keys = true;
                    }
                    if ui
                        .add_enabled(
                            !self.memory.done.is_empty(),
                            Button::new(format!(
                                "Forget converted songs ({})",
                                self.memory.done.len()
                            )),
                        )
                        .on_hover_text(
                            "Songs marked as already converted are offered again. Their files are not deleted.",
                        )
                        .clicked()
                    {
                        forget = true;
                    }
                });
                if ui
                    .button("Clear the failed-songs memory")
                    .on_hover_text("The failed songs are tried afresh next time.")
                    .clicked()
                {
                    clear_memory = true;
                }
                ui.add_space(14.);
                ui.label(RichText::new("How Soundloop works").size(19.).strong().color(pal!(ink)));
                ui.add_space(6.);
                self.how_screen(ui);
            });
        if close {
            self.settings = false;
        }

        if updates != self.updates_from {
            self.updates_from = updates;
            save_now = true;
        }
        if auto_check != self.updates_check {
            self.updates_check = auto_check;
            save_now = true;
        }
        if save_now {
            save_settings(
                &self.services,
                self.services_open,
                self.output_open,
                self.playlist_folders,
                self.dark,
                &side_order_keys(&self.side),
                &self.updates_from,
                self.updates_check,
            );
        }
        if check_now {
            self.check_in_background();
        }
        if order != self.side {
            self.side = order;
            save_settings(
                &self.services,
                self.services_open,
                self.output_open,
                self.playlist_folders,
                self.dark,
                &side_order_keys(&self.side),
                &self.updates_from,
                self.updates_check,
            );
        }
        if open_output && self.picker.is_none() {
            self.open_picker(PickMode::Folder);
        }
        if open_keys {
            self.key_dialog = Some(Default::default());
        }
        if forget {
            let count = self.memory.done.len();
            self.memory.forget_converted();
            memory::save(&self.memory);
            self.notice = Some(Notice {
                kind: NoticeKind::Good,
                text: format!(
                    "Forgot {count} converted song{}. They can all be fetched again.",
                    if count == 1 { "" } else { "s" }
                ),
                retry: false,
            });
        }
        if clear_memory {
            self.memory.failed.clear();
            memory::save(&self.memory);
        }
    }

    fn how_screen(&mut self, ui: &mut Ui) {
        ScrollArea::vertical()
            .id_salt("how-it-works")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                Frame::new()
                    .fill(pal!(soft))
                    .stroke(Stroke::new(1_f32, pal!(border)))
                    .corner_radius(10)
                    .inner_margin(16)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new("HOW SOUNDLOOM WORKS")
                                .size(10.5)
                                .strong()
                                .color(pal!(accent)),
                        );
                        ui.add_space(3.);
                        ui.label(
                            RichText::new("From a shared link to a file you own")
                                .size(24.)
                                .strong()
                                .color(pal!(ink)),
                        );
                        ui.add_space(4.);
                        ui.label(
                            RichText::new(
                                "You choose the songs and the format. Soundloop fetches, checks and converts them - and says so plainly when a song has to fall back.",
                            )
                            .size(13.)
                            .color(pal!(gray)),
                        );
                    });
                ui.add_space(12.);
                ui.columns(2, |cols| {
                    let (first, rest) = cols.split_at_mut(1);
                    let left = &mut first[0];
                    let right = &mut rest[0];
                    let steps: [(&str, &str, &str); 5] = [
                        (
                            "1",
                            "Add the services you use",
                            "Tick them under Add services. They appear in the sidebar and open in your browser, where you sign in as usual. Soundloop never asks for a password.",
                        ),
                        (
                            "2",
                            "Bring in what you want",
                            "Import song takes a link or a typed \"Artist - Title\". Import playlist reads a playlist link, or an exported CSV/TSV matched to files in Music. Add files takes songs you already own.",
                        ),
                        (
                            "3",
                            "Soundloop learns the song facts",
                            "The service's public page gives the title, artist, album, length and cover. An exact copy is looked up in open catalogues, so covers, karaoke and live edits lose.",
                        ),
                        (
                            "4",
                            "It looks for a full copy, in order",
                            "The service's own open stream first, then the exact catalogue match, then a YouTube search, then a second search without \"audio\". Only last comes a 30-second official preview.",
                        ),
                        (
                            "5",
                            "It checks, tags and converts",
                            "A copy more than 25 seconds off is thrown away and the next source tried. The rest gets its song info and cover, is converted with ffmpeg, and is saved in your output folder.",
                        ),
                    ];
                    for (n, heading, body) in steps {
                        Frame::new()
                            .fill(pal!(paper))
                            .stroke(Stroke::new(1_f32, pal!(border)))
                            .corner_radius(9)
                            .inner_margin(12)
                            .show(left, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_top(|ui| {
                                    let (r, _) =
                                        ui.allocate_exact_size(vec2(26., 26.), Sense::hover());
                                    ui.painter().circle_filled(r.center(), 13., pal!(select));
                                    ui.painter().text(
                                        r.center(),
                                        Align2::CENTER_CENTER,
                                        n,
                                        FontId::proportional(13.5),
                                        pal!(accent),
                                    );
                                    ui.add_space(2.);
                                    ui.label(RichText::new(heading).size(14.).strong().color(pal!(ink)));
                                });
                                ui.add_space(3.);
                                ui.label(RichText::new(body).size(12.5).color(pal!(gray)));
                            });
                        left.add_space(8.);
                    }

                    Frame::new()
                        .fill(pal!(paper))
                        .stroke(Stroke::new(1_f32, pal!(border)))
                        .corner_radius(9)
                        .inner_margin(12)
                        .show(right, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new("Where the audio comes from")
                                    .size(14.)
                                    .strong()
                                    .color(pal!(ink)),
                            );
                            ui.add_space(4.);
                            ui.label(
                                RichText::new(
                                    "From the service's own unprotected stream when it offers one, otherwise from a full upload of the same recording in YouTube's open catalogue. Nothing is recorded from your speakers.",
                                )
                                .size(12.5)
                                .color(pal!(gray)),
                            );
                        });
                    right.add_space(8.);
                    Frame::new()
                        .fill(pal!(paper))
                        .stroke(Stroke::new(1_f32, pal!(border)))
                        .corner_radius(9)
                        .inner_margin(12)
                        .show(right, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new("Protected songs").size(14.).strong().color(pal!(ink)),
                            );
                            ui.add_space(4.);
                            ui.label(
                                RichText::new(
                                    "A locked file added from disk waits as a Locked row. Paste its key under Decryption keys and Soundloop unwraps it. Old Apple FairPlay .m4p files cannot be unwrapped - import the same song by link instead.",
                                )
                                .size(12.5)
                                .color(pal!(gray)),
                            );
                        });
                    right.add_space(8.);
                    Frame::new()
                        .fill(pal!(paper))
                        .stroke(Stroke::new(1_f32, pal!(border)))
                        .corner_radius(9)
                        .inner_margin(12)
                        .show(right, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new("Quality").size(14.).strong().color(pal!(ink)));
                            ui.add_space(4.);
                            ui.label(
                                RichText::new(
                                    "MP3 and M4A offer 128 to 320 kbps, OGG its high setting, and FLAC, WAV and AIFF are lossless. Covers embed in MP3, FLAC and M4A. A lossy source is never made better by a lossless setting.",
                                )
                                .size(12.5)
                                .color(pal!(gray)),
                            );
                        });
                    right.add_space(8.);
                    Frame::new()
                        .fill(pal!(paper))
                        .stroke(Stroke::new(1_f32, pal!(border)))
                        .corner_radius(9)
                        .inner_margin(12)
                        .show(right, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new("Where files land").size(14.).strong().color(pal!(ink)),
                            );
                            ui.add_space(4.);
                            ui.label(
                                RichText::new(
                                    "In the output folder you picked. Each imported playlist gets its own subfolder unless you untick \"One subfolder per playlist\"; single songs always go straight to the output folder.",
                                )
                                .size(12.5)
                                .color(pal!(gray)),
                            );
                        });
                    right.add_space(8.);
                    Frame::new()
                        .fill(pal!(paper))
                        .stroke(Stroke::new(1_f32, pal!(border)))
                        .corner_radius(9)
                        .inner_margin(12)
                        .show(right, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new("What stays on this PC")
                                    .size(14.)
                                    .strong()
                                    .color(pal!(ink)),
                            );
                            ui.add_space(4.);
                            ui.label(
                                RichText::new(
                                    "Your service list, output settings, failed-song list and decryption keys. No Soundloop account, no cloud library, no uploads of your files.",
                                )
                                .size(12.5)
                                .color(pal!(gray)),
                            );
                        });
                });
                ui.add_space(12.);
                Frame::new()
                    .fill(pal!(paper))
                    .stroke(Stroke::new(1_f32, pal!(border)))
                    .corner_radius(10)
                    .inner_margin(14)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new("Ready to try it?")
                                        .size(15.)
                                        .strong()
                                        .color(pal!(ink)),
                                );
                                ui.label(
                                    RichText::new(
                                        "Start with the services you use, then import one song. A single song is the easiest way to see the steps.",
                                    )
                                    .size(12.5)
                                    .color(pal!(gray)),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if tool_btn(ui, "♪  Import a song", 144., true) {
                                    self.open_song();
                                }
                                if tool_btn(ui, "Add services…", 122., false) {
                                    self.services_draft = Some(self.services.clone());
                                }
                            });
                        });
                    });
                ui.add_space(6.);
            });
    }
}

#[allow(dead_code)]
fn cover_art(ui: &mut Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 8, Color32::from_rgb(34, 84, 176));
    p.circle_filled(
        rect.center() + vec2(size * 0.24, -size * 0.22),
        size * 0.34,
        Color32::from_rgb(58, 120, 226),
    );
    p.circle_filled(
        rect.center() + vec2(-size * 0.28, size * 0.26),
        size * 0.18,
        Color32::from_rgb(28, 70, 150),
    );
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        "T",
        FontId::proportional(size * 0.46),
        pal!(paper),
    );
}
/// Cuts the infinity mark out of the logo picture, leaving the wordmark and
/// the white page around it behind.
fn logo_crop() -> image::RgbaImage {
    let img = image::load_from_memory(include_bytes!("../logo.png"))
        .map(|i| i.to_rgba8())
        .unwrap_or_else(|_| image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 255, 255, 255])));
    let (w, h) = img.dimensions();
    let scan_bottom = ((h as f32) * 0.64) as u32;
    let inked = |p: &image::Rgba<u8>| {
        p[3] > 24 && !(p[0] > 242 && p[1] > 242 && p[2] > 242)
    };
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (w, 0, scan_bottom, 0);
    for y in 0..scan_bottom {
        for x in 0..w {
            if inked(img.get_pixel(x, y)) {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    if max_x <= min_x || max_y <= min_y {
        return img;
    }
    let pad = ((max_x - min_x) as f32 * 0.05) as u32 + 4;
    let x0 = min_x.saturating_sub(pad);
    let y0 = min_y.saturating_sub(pad);
    let x1 = (max_x + pad).min(w);
    let y1 = (max_y + pad).min(h);
    image::imageops::crop_imm(&img, x0, y0, x1 - x0, y1 - y0).to_image()
}

/// The mark centred on a square white picture, for the header tile and the
/// window icon.
fn logo_tile(px: u32) -> image::RgbaImage {
    let crop = logo_crop();
    let mut canvas = image::RgbaImage::from_pixel(px, px, image::Rgba([255, 255, 255, 255]));
    let room = px as f32 * 0.86;
    let scale = room / crop.width().max(crop.height()).max(1) as f32;
    let nw = ((crop.width() as f32 * scale).round() as u32).clamp(1, px);
    let nh = ((crop.height() as f32 * scale).round() as u32).clamp(1, px);
    let small = image::imageops::resize(&crop, nw, nh, image::imageops::FilterType::Lanczos3);
    image::imageops::overlay(
        &mut canvas,
        &small,
        ((px - nw) / 2) as i64,
        ((px - nh) / 2) as i64,
    );
    canvas
}

fn logo_texture(ctx: &Context) -> TextureHandle {
    let tile = logo_tile(184);
    let image = ColorImage::from_rgba_unmultiplied(
        [tile.width() as usize, tile.height() as usize],
        &tile.into_raw(),
    );
    ctx.load_texture("soundloop-logo", image, TextureOptions::LINEAR)
}

fn logo_icon() -> IconData {
    let tile = logo_tile(256);
    IconData {
        rgba: tile.into_raw(),
        width: 256,
        height: 256,
    }
}

fn logo_art(ui: &mut Ui, logo: Option<&TextureHandle>, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 12, pal!(paper));
    p.rect_stroke(rect, 12, Stroke::new(1_f32, pal!(border)), StrokeKind::Inside);
    if let Some(tex) = logo {
        let inner = rect.shrink(size * 0.08);
        let side = inner.width().min(inner.height());
        let dest = Rect::from_center_size(inner.center(), vec2(side, side));
        p.image(
            tex.id(),
            dest,
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            pal!(paper),
        );
    }
}

fn small_link(ui: &mut Ui, label: &str) -> bool {
    ui.add(
        Button::new(RichText::new(label).size(12.5).color(pal!(accent)))
            .frame(false)
            .min_size(vec2(0., 18.)),
    )
    .on_hover_cursor(CursorIcon::PointingHand)
    .clicked()
}
/// A sidebar row that can be dragged to a new place. `lifted` is the row being
/// carried. The rect comes back so the caller can find the nearest row to the
/// pointer and draw the drop line there.
fn nav_row_drag(ui: &mut Ui, label: &str, lifted: bool) -> (Response, Rect) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::click_and_drag());
    if lifted {
        ui.painter().rect_filled(rect, 6, pal!(select));
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 6, pal!(soft));
    }
    ui.painter().text(
        rect.left_center() + vec2(9., 0.),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.),
        if lifted { pal!(accent) } else { pal!(ink) },
    );
    // A grab handle, so it reads as something that can be picked up.
    ui.painter().text(
        rect.right_center() - vec2(9., 0.),
        Align2::RIGHT_CENTER,
        "\u{2261}",
        FontId::proportional(12.),
        pal!(gray),
    );
    // The line the carried row would drop onto. Worked out from the pointer
    // against this row's own rect, so it does not depend on hover timing.
    let resp = resp.on_hover_cursor(if lifted {
        CursorIcon::Grabbing
    } else {
        CursorIcon::Grab
    });
    (resp, rect)
}

fn nav_row(ui: &mut Ui, label: &str, count: Option<usize>, active: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::click());
    if active {
        ui.painter().rect_filled(rect, 6, pal!(select));
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 6, pal!(soft));
    }
    ui.painter().text(
        rect.left_center() + vec2(9., 0.),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.),
        if active { pal!(accent) } else { pal!(ink) },
    );
    if let Some(n) = count {
        ui.painter().text(
            rect.right_center() - vec2(9., 0.),
            Align2::RIGHT_CENTER,
            n.to_string(),
            FontId::proportional(11.5),
            if active { pal!(accent) } else { pal!(gray) },
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}
/// One tab of the import window: underlined and accent-coloured when it is
/// the tab showing.
/// Draws the row being carried beside the pointer, so it is clear what is
/// moving.
fn paint_dragged(ui: &Ui, label: &str) {
    let Some(pos) = ui.ctx().pointer_latest_pos() else {
        return;
    };
    let at = Rect::from_min_size(pos + vec2(14., -12.), vec2(168., 26.));
    ui.painter()
        .rect(at, 6, pal!(paper), Stroke::new(1_f32, pal!(accent)), StrokeKind::Inside);
    ui.painter().text(
        at.left_center() + vec2(9., 0.),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.),
        pal!(ink),
    );
}

fn tab_btn(ui: &mut Ui, tab: &mut ImportTab, this: ImportTab, label: &str, width: f32) {
    let on = *tab == this;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 30.), Sense::click());
    if on {
        ui.painter().rect_filled(
            Rect::from_min_max(
                pos2(rect.left(), rect.bottom() - 2.),
                rect.right_bottom(),
            ),
            1,
            pal!(accent),
        );
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(13.5),
        if on { pal!(accent) } else { pal!(gray) },
    );
    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        *tab = this;
    }
}

fn tool_btn(ui: &mut Ui, label: &str, width: f32, primary: bool) -> bool {
    let (fill, fg) = if primary {
        (pal!(accent), pal!(paper))
    } else {
        (pal!(soft), pal!(ink))
    };
    ui.add_sized(
        [width, 34.],
        Button::new(RichText::new(label).size(13.5).strong().color(fg))
            .fill(fill)
            .corner_radius(7),
    )
    .clicked()
}
fn codec_name(f: usize) -> &'static str {
    ["MP3 (LAME)", "FLAC", "PCM 16-bit", "AAC", "Vorbis", "PCM 16-bit"][f]
}
fn quality_name(f: usize, q: usize) -> &'static str {
    if matches!(f, 0 | 3) {
        ["128 kbps", "192 kbps", "256 kbps", "320 kbps"][q]
    } else if f == 4 {
        "High quality"
    } else {
        "Lossless"
    }
}
fn short_path(p: &str, max: usize) -> String {
    let count = p.chars().count();
    if count <= max {
        p.to_string()
    } else {
        let tail: Vec<char> = p.chars().skip(count - max.saturating_sub(2)).collect();
        format!("?{}", tail.into_iter().collect::<String>())
    }
}

#[cfg(windows)]
extern "C" {
    /// The icon and version stamp the build step embeds.
    static SoundloopResources: u8;
}

/// Points at them, so the linker keeps the resource section instead of
/// dropping it as unused.
#[cfg(windows)]
#[used]
#[link_section = ".rdata$soundloomres"]
static RESOURCES: &u8 = unsafe { &SoundloopResources };

/// Kept in step with the version stamp the build step embeds.
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> eframe::Result {
    std::panic::set_hook(Box::new(|info| {
        let text = format!("{info}\n");
        let _ = fs::write(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("panic.txt"),
            text,
        );
    }));
    // Removal can be asked for on the command line (the entry in Settings >
    // Apps does that). It is done here, before any window, so the program can
    // shut down on its own and the folder can be cleared.
    let asked_remove = std::env::args().any(|a| a == "--uninstall");
    let shot = std::env::args().skip_while(|s| s != "--screenshot").nth(1);
    if asked_remove && shot.is_none() {
        match update::uninstall() {
            Ok(()) => return Ok(()),
            Err(e) => {
                let _ = e;
                return Ok(());
            }
        }
    }
    let mut viewport = ViewportBuilder::default()
        .with_inner_size([1090., 740.])
        .with_min_inner_size([920., 640.])
        .with_icon(logo_icon());
    if shot.is_some() {
        viewport = viewport.with_active(false);
        // Windows: the picture is taken with the window kept behind the rest,
        // and a covered window still draws there. A Mac stops drawing a
        // covered window, so there it is only kept from taking focus.
        if cfg!(windows) {
            viewport = viewport.with_window_level(WindowLevel::AlwaysOnBottom);
        }
        // `--size 900x640` sizes the window for a screenshot, so the cramped
        // cases can be looked at without resizing by hand.
        if let Some(size) = std::env::args()
            .skip_while(|a| a != "--size")
            .nth(1)
            .and_then(|s| {
                let (w, h) = s.split_once('x')?;
                Some([w.trim().parse().ok()?, h.trim().parse().ok()?])
            })
        {
            viewport = viewport.with_inner_size(size);
        }
    }
    let prefs = load_settings();
    // `mut` is only needed where the event loop builder is set, on macOS.
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    // A screenshot run must not pull the Mac out from under whatever the person
    // is doing in another program.
    #[cfg(target_os = "macos")]
    if shot.is_some() {
        use winit::platform::macos::EventLoopBuilderExtMacOS as _;
        options.event_loop_builder = Some(Box::new(|b| {
            b.with_activate_ignoring_other_apps(false);
        }));
    }
    eframe::run_native(
        "Soundloop",
        options,
        Box::new(move |cc| {
            // A saved dark choice is used from the first frame, so the window
            // never flashes light.
            if prefs.dark {
                set_palette(DARK);
            }
            if !prefs.side.is_empty() && prefs.side != SIDE_ORDER.to_vec() {
                // The saved order is already the one in use; nothing to do.
            }
            cc.egui_ctx.set_theme(if prefs.dark { Theme::Dark } else { Theme::Light });
            apply_style(&cc.egui_ctx);
            cc.egui_ctx.style_mut(|s| {
                s.spacing.interact_size.y = 30.;
                s.text_styles
                    .insert(TextStyle::Body, FontId::proportional(15.));
            });
            let mut app = Studio {
                startup_check: std::env::args().any(|a| a == "--check-startup"),
                shot,
                // `--services` is the services window, `--settings` the
                // Settings screen below.
                services_draft: std::env::args()
                    .any(|a| a == "--services")
                    .then(|| prefs.services.clone()),
                services: prefs.services,
                services_open: prefs.open,
                output_open: prefs.output_open,
                playlist_folders: prefs.folders,
                updates_from: prefs.updates_from.clone(),
                updates_check: prefs.updates_check,
                keys: drm::load_keys(),
                memory: memory::load(),
                dark: prefs.dark,
                settings: false,
                side: if prefs.side.is_empty() {
                    SIDE_ORDER.to_vec()
                } else {
                    prefs.side
                },
                folder: home_dir().join("Music").join("Soundloom"),
                quality: 3,
                ..Default::default()
            };
            // The automatic look waits a second so it never holds up the
            // first frame, and only runs for an installed copy with a place
            // set and the checkbox left on.
            if app.updates_check && update::is_installed() {
                let ctx = cc.egui_ctx.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(1200));
                    ctx.request_repaint();
                    AUTO.store(true, std::sync::atomic::Ordering::SeqCst);
                });
            }
            app.logo = Some(logo_texture(&cc.egui_ctx));
            if std::env::args().any(|a| a == "--demo") {
                app.demo();
            }
            if std::env::args().any(|a| a == "--settings") {
                app.settings = true;
            }
            if std::env::args().any(|a| a == "--updates") {
                app.open_updates();
            }
            // A playlist caught mid-conversion, to show the add-song button.
            if std::env::args().any(|a| a == "--adding") {
                for t in app.files.iter_mut() {
                    t.dest = Some("Night Drive".into());
                }
                if let Some(t) = app.files.get_mut(0) {
                    t.result = None;
                    t.preview = false;
                    t.phase = Some("Downloading from the best source…".into());
                    t.progress = 0.38;
                }
                app.current = Some(0);
                app.converting = Some(0);
                let (tx, rx) = channel::<web::Job>();
                std::mem::forget(tx);
                app.rx = Some(rx);
            }
            if std::env::args().any(|a| a == "--add-dialog") {
                app.add_target = Some("Night Drive".into());
                let mut dlg = SongDialog::default();
                dlg.text = "Massive Attack - Teardrop".into();
                app.song_dialog = Some(dlg);
            }
            if std::env::args().any(|a| a == "--output-closed") {
                app.output_open = false;
            } else if std::env::args().any(|a| a == "--output-open") {
                app.output_open = true;
            }
            if std::env::args().any(|a| a == "--failures") {
                app.past = false;
                app.failures = true;
            }
            if std::env::args().any(|a| a == "--about") {
                app.about = true;
            }
            if std::env::args().any(|a| a == "--keys") {
                app.key_dialog = Some(KeyDialog {
                    text: fs::read_to_string(drm::keys_path()).unwrap_or_default(),
                    error: None,
                    saved: false,
                });
            }
            if std::env::args().any(|a| a == "--song") {
                let mut dlg = SongDialog::default();
                dlg.text = "Massive Attack - Teardrop".into();
                app.song_dialog = Some(dlg);
            }
            if std::env::args().any(|a| a == "--devices") {
                let mut dlg = DeviceDialog::default();
                let demo = default_music_dir();
                if demo.is_dir() {
                    dlg.manual = Some(demo.clone());
                    dlg.devices.retain(|d| d.root != demo);
                    dlg.devices.insert(0, device::manual(&demo));
                    dlg.sel = 0;
                }
                app.device_dialog = Some(dlg);
            }
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembered_failures_requeue_once_and_clear_when_saved() {
        let mut app = Studio::default();
        let w = web::WebTrack::blank(
            "Teardrop".into(),
            "Massive Attack".into(),
            "spotify",
            "https://open.spotify.com/track/x".into(),
        );
        app.memory.missed(&w, "HTTP 403");
        let key = memory::key(&w);
        assert_eq!(app.queue_remembered(&[key.clone()]), vec![0]);
        assert!(app.files[0].include);
        // Asking again reuses the row instead of adding a second copy.
        assert_eq!(app.queue_remembered(&[key.clone()]), vec![0]);
        assert_eq!(app.files.len(), 1);
        // A save takes it off the failed list and remembers it as converted.
        app.memory.saved(&w, Path::new("C:/Music/Teardrop.mp3"), true);
        assert!(app.memory.failed.is_empty());
        assert!(app.memory.is_done(&key));
    }

    #[test]
    fn logo_is_cropped_to_its_mark_and_stays_on_a_square_picture() {
        let crop = logo_crop();
        assert!(crop.width() > crop.height());
        let tile = logo_tile(64);
        assert_eq!(tile.dimensions(), (64, 64));
        let ink = tile
            .pixels()
            .filter(|p| p[0] < 235 || p[1] < 235 || p[2] < 235)
            .count();
        assert!(ink > 200, "the mark should be visible on the tile");
        assert_eq!(tile.get_pixel(0, 0), &image::Rgba([255, 255, 255, 255]));
    }

    #[test]
    fn the_release_repository_is_the_default_update_place() {
        // A fresh install, and a settings file written before updates existed,
        // both read from the release repository.
        assert_eq!(load_settings().updates_from, RELEASE_REPO);
        assert_eq!(parse_settings("{}").updates_from, RELEASE_REPO);
        // Pointing it elsewhere still wins, and so does clearing it.
        // Something typed there wins over the default.
        let mine = r#"{"updates":"https://example.com/u"}"#;
        // A local folder keeps its backslashes.
        let folder = "{\"updates\":\"C:\\\\updates\"}";
        assert_eq!(parse_settings(folder).updates_from, "C:\\updates");
        assert_eq!(parse_settings(mine).updates_from, "https://example.com/u");
        // A blank field falls back to the default rather than nothing.
        assert_eq!(parse_settings(r#"{"updates":""}"#).updates_from, RELEASE_REPO);
        // And the address is read as that repository.
        assert_eq!(
            update::github_repo(RELEASE_REPO),
            Some(("idlerope641".to_string(), "SoundLoop-Mac".to_string()))
        );
    }

    #[test]
    fn reads_saved_service_settings() {
        let prefs = parse_settings(r#"{"services":["spotify","deezer"],"open":true}"#);
        assert_eq!(prefs.services.len(), 2);
        assert!(prefs.services.contains("spotify") && prefs.services.contains("deezer"));
        assert!(prefs.open);
        // Output settings start unfolded when the file doesn't say otherwise.
        assert!(prefs.output_open);
        // Playlists start out in their own subfolder.
        assert!(prefs.folders);
        let prefs = parse_settings(r#"{"services":[],"folders":false}"#);
        assert!(!prefs.folders);
        let prefs = parse_settings(r#"{"services":["nope","tidal"]}"#);
        assert_eq!(
            prefs.services.iter().copied().collect::<Vec<_>>(),
            vec!["tidal"]
        );
        assert!(!prefs.open);
        let prefs = parse_settings(r#"{"services":[],"output_open":false}"#);
        assert!(!prefs.output_open);
        let prefs = parse_settings("not json");
        assert!(prefs.services.is_empty() && !prefs.open && prefs.output_open);
        // Saving writes the same shape the reader expects.
        let mut ids = BTreeSet::new();
        ids.insert("bandcamp");
        let text = serde_json::json!({"services": ids, "open": false, "output_open": false, "folders": false}).to_string();
        assert_eq!(parse_settings(&text).services.len(), 1);
        assert!(!parse_settings(&text).output_open);
        assert!(!parse_settings(&text).folders);
    }

    #[test]
    fn the_video_import_sits_under_transfer() {
        let n = |i: SideItem| SIDE_ORDER.iter().position(|x| *x == i).unwrap();
        assert_eq!(n(SideItem::Video), n(SideItem::Transfer) + 1);
    }

    #[test]
    fn a_saved_order_is_kept_and_gaps_are_filled() {
        let keys: Vec<String> = ["video", "song", "transfer"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let order = side_order_from(&keys);
        assert_eq!(order[..3], [SideItem::Video, SideItem::Song, SideItem::Transfer]);
        // Entries the saved list never heard of are appended, not lost.
        assert_eq!(order.len(), SIDE_ORDER.len());
        assert!(order.contains(&SideItem::Playlist) && order.contains(&SideItem::Player));
        // A nonsense name is ignored and a repeat does not double up.
        let odd: Vec<String> = ["nope", "video", "video"].iter().map(|s| s.to_string()).collect();
        let order = side_order_from(&odd);
        assert_eq!(order[0], SideItem::Video);
        assert_eq!(order.iter().filter(|i| **i == SideItem::Video).count(), 1);
        assert_eq!(order.len(), SIDE_ORDER.len());
        // And the order survives the trip through settings.
        let words = side_order_keys(&order);
        assert_eq!(side_order_from(&words), order);
    }

    #[test]
    fn dragging_moves_a_row_where_it_was_dropped() {
        // Video dragged onto the top of the list.
        let order = SIDE_ORDER.to_vec();
        let moved = moved_to(&order, 3, 0, false);
        assert_eq!(moved[0], SideItem::Video);
        assert_eq!(moved.len(), SIDE_ORDER.len());
        // Song dragged below Playlist: it ends up just under it, not on it.
        let moved = moved_to(&order, 0, 1, true);
        assert_eq!(moved[..2], [SideItem::Playlist, SideItem::Song]);
        // Dragging down past the end leaves it last, not out of bounds.
        let moved = moved_to(&order, 0, 4, true);
        assert_eq!(*moved.last().unwrap(), SideItem::Song);
        assert_eq!(moved.len(), SIDE_ORDER.len());
        // Dropping a row on itself keeps everything as it was.
        assert_eq!(moved_to(&order, 2, 2, false), order);
        assert_eq!(moved_to(&order, 2, 2, true), order);
        // Nothing is lost or doubled.
        let mut seen = moved_to(&order, 4, 0, false);
        seen.sort_by_key(|i| i.key());
        let mut want = order.clone();
        want.sort_by_key(|i| i.key());
        assert_eq!(seen, want);
    }

    #[test]
    fn the_order_is_saved_with_the_other_settings() {
        let prefs = parse_settings(
            r#"{"services":["spotify"],"side":["player","video"],"dark":true}"#,
        );
        assert_eq!(prefs.side[0], SideItem::Player);
        assert!(prefs.dark, "the rest of the settings still read");
        // An old file without an order falls back to the usual one.
        assert_eq!(parse_settings("{}").side, SIDE_ORDER.to_vec());
    }

    #[test]
    fn a_youtube_link_is_told_from_other_links() {
        assert!(youtube_link("https://www.youtube.com/watch?v=abcdefghijk"));
        assert!(youtube_link("https://youtu.be/abcdefghijk"));
        // Other services stay audio, and a YouTube Music song link is audio.
        assert!(!youtube_link("https://open.spotify.com/track/abc"));
        assert!(!youtube_link("https://music.youtube.com/some-song"));
        assert!(!youtube_link("Artist - Title"));
    }

    #[test]
    fn the_window_opens_on_the_tab_it_was_asked_for() {
        let mut app = Studio::default();
        app.open_song();
        assert_eq!(app.song_dialog.as_ref().unwrap().tab, ImportTab::Song);
        app.open_video();
        let dlg = app.song_dialog.as_ref().unwrap();
        assert_eq!(dlg.tab, ImportTab::Video);
        // Reopening the song tab resets it, so the choice is not sticky.
        app.open_song();
        assert_eq!(app.song_dialog.as_ref().unwrap().tab, ImportTab::Song);
    }

    #[test]
    fn a_video_song_keeps_its_picture_when_saved() {
        let dir = std::env::temp_dir().join("soundloop-video-test");
        let _ = fs::create_dir_all(&dir);
        let raw = dir.join("downloaded.mp4");
        fs::write(&raw, b"picture and sound").unwrap();
        let mut t = web::WebTrack::blank("Clip".into(), "Band".into(), "youtube", String::new());
        t.video = true;
        let out = web::keep_video_for_test(&t, &raw, &dir, "Band - Clip");
        let out = out.expect("the video is saved");
        assert_eq!(out.extension().unwrap(), "mp4");
        assert_eq!(fs::read(&out).unwrap(), b"picture and sound");
        // A second copy gets its own name instead of overwriting.
        let again = web::keep_video_for_test(&t, &raw, &dir, "Band - Clip").unwrap();
        assert_ne!(again, out);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_track_says_audio_unless_video_is_asked_for() {
        assert!(!web::WebTrack::blank("A".into(), "B".into(), "youtube", String::new()).video);
    }

    #[test]
    fn the_toolbar_fits_the_narrowest_window() {
        // The search box used to be a fixed 210px after six fixed-width
        // buttons, which pushed it over the right-hand edge and under the
        // look switch. Now the three widest buttons left and the box shrinks.
        const BUTTONS: [f32; 4] = [112., 136., 146., 158.];
        const MIN_WIDTH: f32 = 920.;
        const PADDING: f32 = 14. * 2.;
        const GAPS: f32 = 8. * 5.;
        const SWITCH: f32 = 92.;
        const MENU: f32 = 60.;
        let left: f32 = BUTTONS.iter().sum();
        let fixed = left + PADDING + GAPS + SWITCH + MENU;
        let room = (MIN_WIDTH - fixed).clamp(90., 210.);
        assert!(
            left + PADDING + GAPS + room + SWITCH + MENU <= MIN_WIDTH,
            "the toolbar must fit without covering a button"
        );
        assert!(room >= 90., "the search box must stay usable");
    }

    #[test]
    fn a_queue_row_is_not_white_in_the_dark_look() {
        for role in [DARK.row, DARK.row_hover, DARK.busy_bg, DARK.well] {
            let sum = role.r() as u16 + role.g() as u16 + role.b() as u16;
            assert!(sum < 480, "a stripe would glow on a dark panel: {role:?}");
        }
        // And the light look keeps its stripes near-white.
        let light = LIGHT.row.r() as u16 + LIGHT.row.g() as u16 + LIGHT.row.b() as u16;
        assert!(light > 700);
    }

    #[test]
    fn the_dark_choice_is_remembered_and_off_by_default() {
        assert!(!parse_settings("{}").dark);
        assert!(parse_settings(r#"{"dark":true}"#).dark);
        // A file saved by Notepad starts with a byte-order mark, which the
        // JSON reader rejects unless it is stripped.
        let wrote = format!("\u{feff}{}", r#"{"dark":true,"services":["deezer"]}"#);
        let prefs = parse_settings(&wrote);
        assert!(prefs.dark, "the mark must not hide the setting");
        assert_eq!(prefs.services.len(), 1);
    }

    #[test]
    fn both_looks_have_every_colour_and_differ() {
        // If a role were missing from one palette a surface would stay light.
        assert_ne!(LIGHT.paper, DARK.paper);
        assert_ne!(LIGHT.ink, DARK.ink);
        assert_ne!(LIGHT.dim, DARK.dim);
        // The text has to be the lighter of the pair in the dark look.
        assert!(DARK.ink.r() as u16 + DARK.ink.g() as u16 + DARK.ink.b() as u16
            > DARK.paper.r() as u16 + DARK.paper.g() as u16 + DARK.paper.b() as u16);
    }

    #[test]
    fn playlist_subfolder_and_single_song_folder() {
        let root = Path::new("C:/Music/Soundloop");
        assert_eq!(
            save_dir(root, Some("Road Trip"), true),
            PathBuf::from("C:/Music/Soundloop/Road Trip")
        );
        assert_eq!(save_dir(root, Some("Road Trip"), false), root);
        // Single songs and untagged files use the output folder itself.
        assert_eq!(save_dir(root, None, true), root);
        assert_eq!(save_dir(root, Some(""), true), root);
    }

    #[test]
    fn progress_messages_fill_the_bar_and_never_go_back() {
        let a = phase_progress(0.0, "Downloading 50%");
        assert!((a - 0.36).abs() < 0.001, "{a}");
        let b = phase_progress(a, "Converting 50%");
        assert!((b - 0.90).abs() < 0.001, "{b}");
        let c = phase_progress(b, "Trying another copy\u{2026}");
        assert!((c - b).abs() < 0.001);
    }

    #[test]
    fn playlist_lists_the_folder_so_next_track_works() {
        let dir = std::env::temp_dir().join(format!("soundloom-list-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let one = dir.join("One.mp3");
        let two = dir.join("Two.mp3");
        fs::write(&one, b"a").unwrap();
        fs::write(&two, b"b").unwrap();
        let mk = |p: PathBuf| Track {
            path: p.clone(),
            result: Some(Ok(p)),
            include: true,
            web: None,
            phase: None,
            preview: false,
            locate_note: None,
            lock: None,
            dest: None,
            progress: 1.0,
        };
        let files = vec![mk(one), mk(two.clone())];
        // The clicked song goes first, so the player starts on it.
        let list = playlist_for(&files, &dir, Some(&two)).unwrap();
        let text = fs::read_to_string(&list).unwrap();
        assert!(text.starts_with("#EXTM3U"));
        assert_eq!(text.lines().nth(2), Some("Two.mp3"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn now_next_track_plays_the_rest_of_the_folder() {
        let dir = std::env::temp_dir().join(format!("soundloom-folder-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        // Two songs from an earlier run that are no longer in the list, plus
        // a note file that is not audio.
        fs::write(dir.join("Aaa.mp3"), b"a").unwrap();
        fs::write(dir.join("Zzz.mp3"), b"z").unwrap();
        fs::write(dir.join("notes.txt"), b"n").unwrap();
        let now = dir.join("Mmm.mp3");
        fs::write(&now, b"m").unwrap();
        let files = vec![Track {
            path: now.clone(),
            result: Some(Ok(now.clone())),
            include: true,
            web: None,
            phase: None,
            preview: false,
            locate_note: None,
            lock: None,
            dest: None,
            progress: 1.0,
        }];
        let list = playlist_for(&files, &dir, Some(&now)).unwrap();
        let text = fs::read_to_string(&list).unwrap();
        let songs: Vec<&str> = text
            .lines()
            .filter(|l| !l.starts_with('#') && !l.is_empty())
            .collect();
        // The clicked song first, then the rest of the folder so Next works.
        assert_eq!(songs, vec!["Mmm.mp3", "Aaa.mp3", "Zzz.mp3"]);
        assert!(!text.contains("notes.txt"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn added_song_joins_the_converting_playlist() {
        let mut app = Studio::default();
        app.files.push(Track {
            path: PathBuf::from("one.mp3"),
            result: None,
            include: true,
            web: None,
            phase: None,
            preview: false,
            locate_note: None,
            lock: None,
            dest: Some("Night Drive".into()),
            progress: 0.0,
        });
        app.enqueue_row(0);
        // The run stays open for the extra song and keeps its playlist folder.
        assert_eq!(app.pending, 1);
        assert!(app.rx.is_some());
        assert!(!app.jobs.is_empty());
        assert_eq!(app.files[0].dest.as_deref(), Some("Night Drive"));
        assert_eq!(
            save_dir(Path::new("root"), app.files[0].dest.as_deref(), true),
            PathBuf::from("root").join("Night Drive")
        );
    }

    #[test]
    fn m3u_entries_ignore_comments_and_blanks() {
        let text = "\u{feff}#EXTM3U\r\n#EXTINF:123,Artist - Song\r\nMusic\\one.mp3\r\n\r\n\"C:\\My Music\\two.flac\"\r\n";
        assert_eq!(
            playlist_entries(text, "m3u"),
            vec!["Music\\one.mp3", "\"C:\\My Music\\two.flac\""]
        );
    }

    #[test]
    fn pls_entries_are_sorted_by_file_number() {
        let text = "[playlist]\nNumberOfEntries=3\nFile10=C:\\Music\\ten.mp3\nTitle1=Nope\nFile1=C:\\Music\\one.mp3\nFile2=C:\\Music\\two.mp3\n";
        assert_eq!(
            playlist_entries(text, "pls"),
            vec![
                "C:\\Music\\one.mp3",
                "C:\\Music\\two.mp3",
                "C:\\Music\\ten.mp3"
            ]
        );
    }

    #[test]
    fn decodes_utf16_playlists() {
        let text = "#EXTM3U\nC:\\Music\\café.mp3\n";
        let mut bytes = vec![0xFF, 0xFE];
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(decode_playlist(&bytes), text);
    }

    #[test]
    fn normalizes_playlist_links() {
        assert_eq!(
            normalize_playlist_link(" spotify:playlist:37i9dQZF1DXcBWIGoYBM5M ").unwrap(),
            "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M"
        );
        assert_eq!(
            normalize_playlist_link("open.spotify.com/playlist/abc").unwrap(),
            "https://open.spotify.com/playlist/abc"
        );
        assert_eq!(
            normalize_playlist_link("HTTPS://music.apple.com/us/playlist/test").unwrap(),
            "HTTPS://music.apple.com/us/playlist/test"
        );
        assert!(normalize_playlist_link("").is_err());
        assert!(normalize_playlist_link("my playlist").is_err());
        assert!(normalize_playlist_link("not a link").is_err());
        assert!(normalize_playlist_link("ftp://example.com/x").is_err());
        assert!(normalize_playlist_link("https://localhost/playlist").is_err());
    }

    #[test]
    fn tells_song_names_from_song_links() {
        assert!(web::looks_like_link("https://open.spotify.com/track/abc"));
        assert!(web::looks_like_link("spotify:track:abc"));
        assert!(web::looks_like_link("music.apple.com/us/album/x/1?i=2"));
        assert!(!web::looks_like_link("Massive Attack - Teardrop"));
        assert!(!web::looks_like_link("AC/DC"));
        assert!(!web::looks_like_link("Hello"));
        assert!(web::find_one("   ").is_err());
    }

    /// Windows keeps the drive form; the Mac twin below covers the other side.
    #[test]
    #[cfg(windows)]
    fn file_url_decodes_to_windows_path() {
        let p = file_url_to_path("file:///C:/Music/My%20Song.mp3").unwrap();
        assert_eq!(p, PathBuf::from(r"C:\Music\My Song.mp3"));
    }
    /// The same function on the Mac side: a Windows drive path is turned into
    /// slashes, and a plain Mac path keeps its own form.
    #[test]
    #[cfg(not(windows))]
    fn file_url_decodes_to_a_posix_path() {
        let p = file_url_to_path("file:///C:/Music/My%20Song.mp3").unwrap();
        assert_eq!(p, PathBuf::from("/C:/Music/My Song.mp3"));
        let q = file_url_to_path("file:///Users/me/Music/My%20Song.mp3").unwrap();
        assert_eq!(q, PathBuf::from("/Users/me/Music/My Song.mp3"));
    }

    #[test]
    fn converts_and_decodes_every_format_without_overwriting() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target")
            .join(format!("audio-test-{}",std::process::id()));
        fs::create_dir(&dir).unwrap();
        let source = dir.join("Tone.wav");
        assert!(engine().args(["-v","error","-f","lavfi","-i","sine=duration=0.25"])
            .arg(&source).status().unwrap().success());

        let original = fs::read(&source).unwrap();
        for (index, name) in FORM.iter().enumerate() {
            let path = convert(source.clone(),dir.clone(), index,"192k", None).unwrap();
            assert_ne!(source,path);
            assert!(engine().args(["-v","error","-xerror","-i"]).arg(&path)
                .args(["-f","null","-"]).status().unwrap().success(),"{name}");
            fs::remove_file(path).unwrap();
        }
        assert_eq!(original,fs::read(&source).unwrap());
        fs::remove_file(source).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn conversion_tags_songs_and_embeds_cover_art() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target")
            .join(format!("tag-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let source = dir.join("Tone.wav");
        assert!(engine().args(["-v","error","-f","lavfi","-i","sine=duration=0.25"])
            .arg(&source).status().unwrap().success());
        let cover = dir.join("cover.jpg");
        assert!(engine()
            .args(["-v","error","-f","lavfi","-i","color=c=red:s=200x200:d=0.1","-frames:v","1","-y"])
            .arg(&cover).status().unwrap().success());
        let meta = Meta {
            title: "Tone Song".into(),
            artist: "Tone Band".into(),
            album: "Tone LP".into(),
            album_artist: "Tone Band".into(),
            track: "1/12".into(),
            year: "1999".into(),
            genre: "Rock".into(),
            cover: Some(cover),
            cover_kind: Some(ImageKind::Jpeg),
        };
        for (f, name) in [(0usize, "mp3"), (1, "flac"), (3, "m4a")] {
            let out = convert(source.clone(), dir.clone(), f, "192k", Some(&meta)).unwrap();
            let tags = engine().args(["-v","error","-i"]).arg(&out)
                .args(["-f","ffmetadata","-"]).output().unwrap();
            let text = String::from_utf8_lossy(&tags.stdout).into_owned();
            assert!(text.contains("Tone Song"), "{name}: {text}");
            assert!(text.contains("Tone Band"), "{name}: {text}");
            assert!(text.contains("Tone LP"), "{name}: {text}");
            let pic = dir.join(format!("pic{name}.jpg"));
            engine().args(["-v","error","-i"]).arg(&out).arg(&pic).output().unwrap();
            let size = fs::metadata(&pic).map(|m| m.len()).unwrap_or(0);
            assert!(size > 200, "{name}: no cover art extracted ({size} bytes)");
        }
        let plain = convert(source.clone(), dir.clone(), 0, "192k", None).unwrap();
        assert!(plain.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mp3_art_is_written_where_windows_reads_it() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("art-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let source = dir.join("Tone.wav");
        assert!(engine()
            .args(["-v", "error", "-f", "lavfi", "-i", "sine=duration=0.2"])
            .arg(&source)
            .status()
            .unwrap()
            .success());
        let cover = dir.join("cover.jpg");
        assert!(engine()
            .args([
                "-v", "error", "-f", "lavfi", "-i", "color=c=red:s=600x600:d=0.1",
                "-frames:v", "1", "-y"
            ])
            .arg(&cover)
            .status()
            .unwrap()
            .success());
        let meta = Meta {
            title: "Art Song".into(),
            artist: "Art Band".into(),
            album: "Art LP".into(),
            album_artist: "Art Band".into(),
            track: "2/9".into(),
            year: "2001".into(),
            genre: "Pop".into(),
            cover: Some(cover),
            cover_kind: Some(ImageKind::Jpeg),
        };
        let out = convert(source, dir.clone(), 0, "192k", Some(&meta)).unwrap();
        let bytes = fs::read(&out).unwrap();

        // Tags Windows Media Player reads: 2.3, and the picture typed as the
        // front cover rather than "Other".
        assert_eq!(bytes[3], 3, "ID3 version should be 2.3");
        let at = bytes
            .windows(4)
            .position(|w| w == b"APIC")
            .expect("no cover-art frame");
        let mut i = at + 4 + 4 + 2 + 1;
        while bytes[i] != 0 {
            i += 1; // skip the mime type
        }
        assert_eq!(bytes[i + 1], 3, "picture type should be front cover");

        // And the frame still extracts as a picture, so the bytes are intact.
        let back = dir.join("back.jpg");
        assert!(engine()
            .args(["-v", "error", "-i"])
            .arg(&out)
            .arg(&back)
            .status()
            .unwrap()
            .success());
        assert!(fs::metadata(&back).unwrap().len() > 200);

        let tags = engine()
            .args(["-v", "error", "-i"])
            .arg(&out)
            .args(["-f", "ffmetadata", "-"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&tags.stdout).into_owned();
        for want in ["Art LP", "2001", "Pop", "2/9"] {
            assert!(text.contains(want), "missing {want}: {text}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_webp_cover_is_re_encoded_for_old_players() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("webp-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let source = dir.join("Tone.wav");
        assert!(engine()
            .args(["-v", "error", "-f", "lavfi", "-i", "sine=duration=0.2"])
            .arg(&source)
            .status()
            .unwrap()
            .success());
        // A WebP picture, which some services hand out and old tag readers
        // cannot embed as-is.
        let cover = dir.join("cover.webp");
        assert!(engine()
            .args([
                "-v", "error", "-f", "lavfi", "-i", "color=c=blue:s=600x600:d=0.1",
                "-frames:v", "1", "-y"
            ])
            .arg(&cover)
            .status()
            .unwrap()
            .success());
        let meta = Meta {
            title: "Web Song".into(),
            artist: "Web Band".into(),
            album: "Web LP".into(),
            album_artist: "Web Band".into(),
            track: String::new(),
            year: String::new(),
            genre: String::new(),
            cover: Some(cover),
            cover_kind: Some(ImageKind::Webp),
        };
        let out = convert(source, dir.clone(), 0, "192k", Some(&meta)).unwrap();
        let bytes = fs::read(&out).unwrap();
        let at = bytes.windows(4).position(|w| w == b"APIC").expect("no art");
        let mime_start = at + 4 + 4 + 2 + 1;
        let mime_len = bytes[mime_start..].iter().position(|b| *b == 0).unwrap();
        let mime = String::from_utf8_lossy(&bytes[mime_start..mime_start + mime_len]).into_owned();
        assert_eq!(mime, "image/jpeg", "picture should be re-encoded to JPEG");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_local_playlist_and_counts_skips() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("playlist-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("music")).unwrap();
        fs::write(dir.join("music").join("one.mp3"), b"x").unwrap();
        fs::write(dir.join("cover.jpg"), b"x").unwrap();
        fs::write(
            dir.join("list.m3u"),
            "#EXTM3U\nmusic/one.mp3\nmusic/missing.mp3\nhttps://example.com/stream\ncover.jpg\nmusic\\one.mp3\n",
        )
        .unwrap();
        let pl = read_playlist(&dir.join("list.m3u")).unwrap();
        assert_eq!(pl.tracks.len(), 1);
        assert_eq!(pl.missing, 1);
        assert_eq!(pl.streams, 1);
        assert_eq!(pl.skipped, 1);

        let mut studio = Studio::default();
        studio.add(vec![dir.join("list.m3u")]);
        assert_eq!(studio.files.len(), 1);
        let msg = &studio.notice.as_ref().unwrap().text;
        assert!(msg.contains("Added 1 track from list.m3u"));
        assert!(msg.contains("1 web stream not downloaded"));
        // A playlist's songs are tagged for their own output subfolder.
        assert_eq!(studio.files[0].dest, Some("list".into()));

        // A protected song is accepted as a Locked row instead of being skipped.
        let tone = dir.join("tone.m4a");
        assert!(engine()
            .args(["-v", "error", "-f", "lavfi", "-i", "sine=duration=1"])
            .args(["-c:a", "aac", "-y"])
            .arg(&tone)
            .status()
            .unwrap()
            .success());
        let enc = dir.join("protected.m4p");
        assert!(engine()
            .args(["-v", "error", "-i"])
            .arg(&tone)
            .args([
                "-c", "copy", "-f", "mp4", "-encryption_scheme", "cenc-aes-ctr", "-encryption_key",
                "00112233445566778899aabbccddeeff", "-encryption_kid",
                "11223344556677889900aabbccddeeff", "-y",
            ])
            .arg(&enc)
            .status()
            .unwrap()
            .success());
        studio.add(vec![enc]);
        assert_eq!(studio.files.len(), 2);
        assert!(studio.files[1].lock.is_some());
        let msg = &studio.notice.as_ref().unwrap().text;
        assert!(msg.contains("copy-protected"), "{msg}");
        assert!(msg.contains("Decryption keys"), "{msg}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unlocks_before_converting_a_protected_song() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("unlock-convert-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let tone = dir.join("tone.m4a");
        assert!(engine()
            .args(["-v", "error", "-f", "lavfi", "-i", "sine=duration=1"])
            .args(["-c:a", "aac", "-y"])
            .arg(&tone)
            .status()
            .unwrap()
            .success());
        let enc = dir.join("Locked Song.m4p");
        assert!(engine()
            .args(["-v", "error", "-i"])
            .arg(&tone)
            .args([
                "-c", "copy", "-f", "mp4", "-encryption_scheme", "cenc-aes-ctr",
                "-encryption_key", "00112233445566778899aabbccddeeff",
                "-encryption_kid", "11223344556677889900aabbccddeeff", "-y",
            ])
            .arg(&enc)
            .status()
            .unwrap()
            .success());
        let out_dir = dir.join("out");
        let missing = convert_unlocked(&enc, out_dir.clone(), 0, "192k", &drm::Keys::default())
            .unwrap_err();
        assert!(missing.contains("copy-protected"), "{missing}");
        let (keys, _) = drm::Keys::parse(
            "11223344556677889900aabbccddeeff 00112233445566778899aabbccddeeff",
        );
        let saved = convert_unlocked(&enc, out_dir.clone(), 0, "192k", &keys).unwrap();
        assert_eq!(saved.file_name().unwrap(), "Locked Song.mp3");
        assert!(engine()
            .args(["-v", "error", "-xerror", "-i"])
            .arg(&saved)
            .args(["-f", "null", "-"])
            .status()
            .unwrap()
            .success());
        let _ = fs::remove_dir_all(&dir);
    }
}

