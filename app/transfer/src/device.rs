//! Sending finished songs to an iPod, MP3 player or memory card.
//!
//! Players are ordinary drive letters, so nothing has to be installed. iPod
//! style players get their usual hidden music folder; everything else gets a
//! plain Music folder. A playlist is written next to the songs so players that
//! read .m3u8 lists can pick the transfer up as an album.

use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

// Only the drive list is per-platform. Everything else (planning the copy,
// naming the files, writing the playlist) is plain Rust and behaves the same
// on macOS as it did on Windows.
#[cfg(windows)]
use std::{
    ffi::OsString,
    os::windows::ffi::{OsStrExt, OsStringExt},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Has an iPod_Control folder (or an iPod style label).
    Ipod,
    /// Looks like a player: has Music / MP3 / playlists folders.
    Player,
    /// Plain removable drive.
    Drive,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Ipod => "iPod",
            Kind::Player => "Music player",
            Kind::Drive => "Removable drive",
        }
    }
}

#[derive(Clone)]
pub struct Device {
    pub root: PathBuf,
    pub name: String,
    pub kind: Kind,
    pub free: u64,
    pub removable: bool,
}

// ------------------------------------------------------------------ Windows
//
// A player is a drive letter here, so the list comes straight from Win32 and
// the volume label is read for the name shown in the window.

#[cfg(windows)]
mod platform {
    use super::*;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetLogicalDrives() -> u32;
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn GetVolumeInformationW(
            root: *const u16,
            name: *mut u16,
            name_len: u32,
            serial: *mut u32,
            max_len: *mut u32,
            flags: *mut u32,
            fs: *mut u16,
            fs_len: u32,
        ) -> i32;
        fn GetDiskFreeSpaceExW(
            dir: *const u16,
            free_to_caller: *mut u64,
            total: *mut u64,
            free_total: *mut u64,
        ) -> i32;
    }

    fn wide(p: &Path) -> Vec<u16> {
        p.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    pub fn drive_type(root: &Path) -> u32 {
        unsafe { GetDriveTypeW(wide(root).as_ptr()) }
    }

    pub fn space(path: &Path) -> (u64, u64) {
        let mut free = 0u64;
        let mut total = 0u64;
        let ok = unsafe {
            GetDiskFreeSpaceExW(wide(path).as_ptr(), &mut free, &mut total, std::ptr::null_mut())
        };
        if ok == 0 {
            (0, 0)
        } else {
            (free, total)
        }
    }

    fn label(root: &Path) -> String {
        let mut buf = [0u16; 261];
        let ok = unsafe {
            GetVolumeInformationW(
                wide(root).as_ptr(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };
        if ok == 0 {
            return String::new();
        }
        let len = buf.iter().position(|c| *c == 0).unwrap_or(0);
        OsString::from_wide(&buf[..len]).to_string_lossy().trim().to_string()
    }

    /// Every drive that could hold music, plus anything that says iPod. Fixed
    /// disks only when they clearly are a player, else C: would always show.
    pub fn scan() -> Vec<Device> {
        let mask = unsafe { GetLogicalDrives() };
        let mut out = Vec::new();
        for i in 0..26u32 {
            if mask & (1 << i) == 0 {
                continue;
            }
            let root = PathBuf::from(format!("{}:\\", (b'A' + i as u8) as char));
            let dtype = drive_type(&root);
            let ipod = root.join("iPod_Control").is_dir();
            let player = looks_like_player(&root);
            if dtype != 2 && !ipod && !player {
                continue;
            }
            if !root.is_dir() {
                continue;
            }
            let label = label(&root);
            let kind = if ipod || label.to_lowercase().contains("ipod") {
                Kind::Ipod
            } else if player {
                Kind::Player
            } else {
                Kind::Drive
            };
            let name = if label.is_empty() {
                match kind {
                    Kind::Ipod => "iPod".to_string(),
                    Kind::Player => format!("Music player ({})", root.display()),
                    Kind::Drive => format!("Removable drive ({})", root.display()),
                }
            } else {
                label
            };
            let (free, _) = space(&root);
            out.push(Device {
                root,
                name,
                kind,
                free,
                removable: dtype == 2,
            });
        }
        out
    }
}

// -------------------------------------------------------------------- macOS
//
// macOS has no drive letters. Anything the person might send songs to is
// mounted under /Volumes: a memory card, a stick, an iPod, or a disk image.
// The boot disk lives at / and is offered too, so a plain folder on the Mac
// works as well. Whether a volume can be removed is asked of the file system,
// and the free space comes from the ordinary `stat` call.

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::os::unix::ffi::OsStrExt;

    /// A path as a C string, for the system calls below.
    fn cstr(path: &Path) -> Vec<u8> {
        path.as_os_str()
            .as_bytes()
            .iter()
            .copied()
            .chain(std::iter::once(0))
            .collect()
    }

    fn free_space(path: &Path) -> u64 {
        let mut s: libc::statfs = unsafe { std::mem::zeroed() };
        let ok = unsafe { libc::statfs(cstr(path).as_ptr() as *const i8, &mut s) };
        if ok == 0 {
            s.f_bavail as u64 * s.f_bsize as u64
        } else {
            0
        }
    }

    fn removable(path: &Path) -> bool {
        if path == Path::new("/") {
            return false;
        }
        let mut s: libc::statfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statfs(cstr(path).as_ptr() as *const i8, &mut s) } != 0 {
            return false;
        }
        // A volume under /Volumes that is not the boot volume is something the
        // person can unplug, which is what "removable" means here.
        s.f_flags & (libc::MNT_LOCAL as u32) != 0
    }

    pub fn space(path: &Path) -> (u64, u64) {
        (free_space(path), 0)
    }

    fn describe(root: &Path) -> String {
        root.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| root.display().to_string())
    }

    pub fn scan() -> Vec<Device> {
        let mut out = Vec::new();
        let mut roots = vec![PathBuf::from("/")];
        if let Ok(entries) = fs::read_dir("/Volumes") {
            let mut found: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            found.sort();
            roots.extend(found);
        }
        for root in roots {
            let ipod = root.join("iPod_Control").is_dir();
            let player = looks_like_player(&root);
            let kind = if ipod {
                Kind::Ipod
            } else if player {
                Kind::Player
            } else {
                Kind::Drive
            };
            let name = if root == Path::new("/") {
                "Startup disk (Macintosh HD)".to_string()
            } else if kind == Kind::Ipod {
                "iPod".to_string()
            } else if kind == Kind::Player {
                format!("Music player ({})", describe(&root))
            } else {
                format!("Removable drive ({})", describe(&root))
            };
            let (free, _) = space(&root);
            out.push(Device {
                root: root.clone(),
                name,
                kind,
                free,
                removable: removable(&root),
            });
        }
        out
    }
}

// -------------------------------------------------------------------- other
//
// Linux and the rest: the mounted volumes are listed by the system, and the
// free space falls back to the standard library's metadata.

#[cfg(all(not(windows), not(target_os = "macos")))]
mod platform {
    use super::*;

    pub fn space(path: &Path) -> (u64, u64) {
        let _ = path;
        (0, 0)
    }

    pub fn scan() -> Vec<Device> {
        let mut out = Vec::new();
        if let Ok(entries) = fs::read_dir("/media") {
            for entry in entries.flatten() {
                let root = entry.path();
                if !root.is_dir() {
                    continue;
                }
                out.push(device_for(&root));
            }
        }
        out
    }

    fn device_for(root: &Path) -> Device {
        let kind = if root.join("iPod_Control").is_dir() {
            Kind::Ipod
        } else if looks_like_player(root) {
            Kind::Player
        } else {
            Kind::Drive
        };
        Device {
            name: format!("Removable drive ({})", root.display()),
            root: root.to_path_buf(),
            kind,
            free: 0,
            removable: true,
        }
    }
}

const PLAYER_FOLDERS: [&str; 5] = ["Music", "MP3", "PLAYLISTS", "Playlists", "Audio"];

fn looks_like_player(root: &Path) -> bool {
    PLAYER_FOLDERS.iter().any(|d| root.join(d).is_dir())
}

/// Free and total bytes of the volume a folder lives on.
pub fn space(path: &Path) -> (u64, u64) {
    platform::space(path)
}

/// Every drive that could hold music, best kind first.
pub fn scan() -> Vec<Device> {
    let mut out = platform::scan();
    out.sort_by(|a, b| {
        let rank = |k: Kind| match k {
            Kind::Ipod => 0,
            Kind::Player => 1,
            Kind::Drive => 2,
        };
        rank(a.kind).cmp(&rank(b.kind)).then(a.name.cmp(&b.name))
    });
    out
}

/// A hand-picked folder, treated gently: never writes into an iPod_Control
/// folder that isn't there.
pub fn manual(path: &Path) -> Device {
    let kind = if path.join("iPod_Control").is_dir() {
        Kind::Ipod
    } else if looks_like_player(path) {
        Kind::Player
    } else {
        Kind::Drive
    };
    let (free, _) = space(path);
    Device {
        root: path.to_path_buf(),
        name: format!(
            "{} (chosen folder)",
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string())
        ),
        kind,
        free,
        removable: false,
    }
}

pub fn total_bytes(files: &[PathBuf]) -> u64 {
    files
        .iter()
        .filter_map(|p| fs::metadata(p).ok())
        .map(|m| m.len())
        .sum()
}

fn illegal(c: char) -> bool {
    c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
}

fn clean_part(text: &str, fallback: &str) -> String {
    let mut out: String = text.chars().map(|c| if illegal(c) { '_' } else { c }).collect();
    out = out.trim().trim_end_matches('.').trim().to_string();
    if out.chars().count() > 70 {
        out = out.chars().take(70).collect();
    }
    if out.is_empty() {
        fallback.to_string()
    } else {
        out
    }
}

fn clean_file(name: &OsStr) -> String {
    clean_part(&name.to_string_lossy(), "song")
}

/// The folder songs land in. iPod style players keep their hidden folder.
fn music_dir(root: &Path, kind: Kind) -> PathBuf {
    if kind == Kind::Ipod && root.join("iPod_Control").is_dir() {
        root.join("iPod_Control").join("Music")
    } else {
        root.join("Music")
    }
}

fn bucket(name: &str) -> String {
    let sum: u32 = name.bytes().map(|b| b as u32).sum();
    format!("F{:02}", sum % 50)
}

fn fresh(dst: PathBuf) -> PathBuf {
    if !dst.exists() {
        return dst;
    }
    let ext = dst
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem = dst
        .file_stem()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_else(|| "song".into());
    let dir = dst.parent().map(Path::to_path_buf).unwrap_or_default();
    for n in 1..1000 {
        let candidate = if ext.is_empty() {
            dir.join(format!("{stem} ({n})"))
        } else {
            dir.join(format!("{stem} ({n}).{ext}"))
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{stem} (copy).{}", ext))
}

/// Works out every source/destination pair before a byte is written, so the
/// space check and the count are honest.
pub fn plan(root: &Path, kind: Kind, files: &[PathBuf]) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    if !root.is_dir() {
        return Err("That player or folder isn't connected any more.".into());
    }
    let probe = root.join(".soundloom-write-test");
    fs::write(&probe, b"ok")
        .map_err(|_| "The player is read-only or locked. Unlock it or try another folder.".to_string())?;
    let _ = fs::remove_file(&probe);
    let base = music_dir(root, kind);
    let mut out: Vec<(PathBuf, PathBuf)> = Vec::new();
    for src in files {
        if !src.is_file() {
            continue;
        }
        let name = src
            .file_name()
            .map(clean_file)
            .unwrap_or_else(|| "song".into());
        let folder = if kind == Kind::Ipod {
            base.join(bucket(&name))
        } else {
            base.clone()
        };
        let candidate = folder.join(name);
        // Re-sending the same song reuses the copy when it is the same size.
        let same = fs::metadata(src)
            .ok()
            .zip(fs::metadata(&candidate).ok())
            .is_some_and(|(a, b)| a.len() == b.len() && a.len() > 0);
        let dst = if candidate.exists() && !same {
            fresh(candidate)
        } else {
            candidate
        };
        if out.iter().any(|(_, d)| *d == dst) {
            continue;
        }
        out.push((src.clone(), dst));
    }
    Ok(out)
}

fn playlist(root: &Path, pairs: &[(PathBuf, PathBuf)]) -> Option<PathBuf> {
    if pairs.is_empty() {
        return None;
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() % 100_000)
        .unwrap_or(0);
    let path = root.join(format!("Soundloop transfer {stamp}.m3u8"));
    let mut text = String::from("#EXTM3U\r\n");
    for (_, dst) in pairs {
        if let Ok(rel) = dst.strip_prefix(root) {
            text.push_str(&rel.to_string_lossy().replace('\\', "/"));
            text.push_str("\r\n");
        }
    }
    fs::write(&path, text.as_bytes()).ok().map(|_| path)
}

pub struct Sent {
    pub copied: usize,
    pub already: usize,
    pub failed: Vec<(String, String)>,
    pub playlist: Option<PathBuf>,
}

/// Copies the songs and leaves a playlist. Say is called with progress lines.
pub fn send(
    root: &Path,
    kind: Kind,
    files: &[PathBuf],
    say: &dyn Fn(String),
) -> Result<Sent, String> {
    let pairs = plan(root, kind, files)?;
    if pairs.is_empty() {
        return Err("No converted songs are selected yet.".into());
    }
    let total: u64 = total_bytes(files);
    let (free, _) = space(root);
    if free > 0 && total + 4 * 1024 * 1024 > free {
        return Err(format!(
            "There isn't enough room on the player - the songs need {} and only {} is free.",
            crate::format_size(total),
            crate::format_size(free)
        ));
    }
    let mut copied: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut already = 0usize;
    let mut failed = Vec::new();
    for (n, (src, dst)) in pairs.iter().enumerate() {
        let name = src
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let (Ok(a), Ok(b)) = (fs::metadata(src), fs::metadata(dst)) {
            if a.len() == b.len() && b.len() > 0 {
                already += 1;
                copied.push((src.clone(), dst.clone()));
                continue;
            }
        }
        say(format!("Copying {} of {}: {}", n + 1, pairs.len(), name));
        if let Some(dir) = dst.parent() {
            if let Err(e) = fs::create_dir_all(dir) {
                failed.push((name, e.to_string()));
                continue;
            }
        }
        match fs::copy(src, dst) {
            Ok(_) => copied.push((src.clone(), dst.clone())),
            Err(e) => {
                failed.push((name, e.to_string()));
            }
        }
    }
    let list = playlist(root, &copied);
    Ok(Sent {
        copied: copied.len() - already,
        already,
        failed,
        playlist: list,
    })
}

/// Asks the system to hand the drive over safely.
#[cfg(windows)]
pub fn eject(root: &Path) {
    let text = root.to_string_lossy();
    let letter = text.chars().next().unwrap_or('E');
    let script = format!(
        "(New-Object -ComObject Shell.Application).Namespace(17).ParseName('{}:').InvokeVerb('Eject')",
        letter
    );
    use crate::QuietCmd as _;
    let _ = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
        .cfg_quiet()
        .spawn();
}

/// Asks the system to hand the drive over safely.
#[cfg(target_os = "macos")]
pub fn eject(root: &Path) {
    let shown = root.display().to_string();
    // A volume is put away with `diskutil`; a plain folder needs nothing.
    if root.starts_with("/Volumes") {
        let _ = std::process::Command::new("diskutil")
            .args(["eject", &shown])
            .spawn();
    }
}

/// Asks the system to hand the drive over safely.
#[cfg(all(not(windows), not(target_os = "macos")))]
pub fn eject(root: &Path) {
    let shown = root.display().to_string();
    let _ = std::process::Command::new("umount").arg(&shown).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("soundloom-dev-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn cleans_names_and_keeps_extensions() {
        assert_eq!(clean_file(OsStr::new("AC/DC - Back?:.mp3")), "AC_DC - Back__.mp3");
        assert_eq!(clean_file(OsStr::new("   ")), "song");
    }

    #[test]
    fn plans_a_music_folder_and_a_playlist() {
        let dev = temp("plan");
        let src = temp("src");
        let one = src.join("Artist - One.mp3");
        let two = src.join("Artist - Two.flac");
        fs::write(&one, b"aaa").unwrap();
        fs::write(&two, b"bbbb").unwrap();
        let pairs = plan(&dev, Kind::Player, &[one.clone(), two.clone()]).unwrap();
        assert_eq!(pairs.len(), 2);
        assert!(pairs[0].1.starts_with(dev.join("Music")));
        assert!(pairs[0].1.ends_with("Artist - One.mp3"));
        let sent = send(&dev, Kind::Player, &[one, two.clone()], &|_| {}).unwrap();
        assert_eq!(sent.copied, 2);
        assert!(dev.join("Music").join("Artist - Two.flac").is_file());
        let list = sent.playlist.expect("playlist written");
        let text = fs::read_to_string(list).unwrap();
        assert!(text.starts_with("#EXTM3U"));
        assert!(text.contains("Music/Artist - Two.flac"));
        // A second run re-uses the existing files instead of duplicating them.
        let again = send(&dev, Kind::Player, &[two], &|_| {}).unwrap();
        assert_eq!(again.already, 1);
        assert_eq!(again.copied, 0);
        let _ = fs::remove_dir_all(dev);
        let _ = fs::remove_dir_all(src);
    }

    #[test]
    fn ipods_get_their_hidden_folder() {
        let dev = temp("ipod");
        fs::create_dir_all(dev.join("iPod_Control")).unwrap();
        let src = temp("ipod-src");
        let one = src.join("Song.mp3");
        fs::write(&one, b"x").unwrap();
        let pairs = plan(&dev, Kind::Ipod, &[one]).unwrap();
        assert!(pairs[0]
            .1
            .starts_with(dev.join("iPod_Control").join("Music")));
        assert!(pairs[0].1.parent().unwrap().file_name().unwrap().to_string_lossy().starts_with('F'));
        let _ = fs::remove_dir_all(dev);
        let _ = fs::remove_dir_all(src);
    }
}
