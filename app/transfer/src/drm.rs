//! Copy protection: spots encrypted songs and unlocks them with a key.
//!
//! A protected (DRM) song is an ordinary MP4/M4A container whose audio samples
//! are encrypted. When the key is known the bundled engine unwraps it
//! (`-decryption_key`), and the result converts like any other file. Keys live
//! in a small text file on this PC, one `key-id key` pair per line.
//!
//! Apple's older FairPlay files (.m4p from the iTunes store) are recognised
//! too; they are reported so the person isn't left guessing why a song won't
//! convert.

use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

/// How much of the file is read when looking for encryption markers.
const HEAD: u64 = 4 * 1024 * 1024;

/// What was found in a file. `None` from [`inspect`] means a plain song.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Lock {
    /// The key id (KID) the song was encrypted with, lower-case hex.
    pub kid: Option<String>,
    /// Encryption scheme as stored in the file (`cenc`, `itunes`, …).
    pub scheme: String,
}

impl Lock {
    /// FairPlay files use Apple's own scheme, which the engine can't unwrap.
    pub fn fairplay(&self) -> bool {
        self.scheme == "itun" || self.scheme == "itunes" || self.scheme == "fairplay"
    }
    /// A short, human key id for the row and the key window.
    pub fn kid_label(&self) -> String {
        match &self.kid {
            Some(kid) => kid.clone(),
            None => "unknown".to_string(),
        }
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Reads a file's head and reports how it is protected.
pub fn inspect(path: &Path) -> Option<Lock> {
    let file = fs::File::open(path).ok()?;
    let mut head = Vec::new();
    file.take(HEAD).read_to_end(&mut head).ok()?;
    let mut kid = None;
    let mut scheme = String::new();
    // `tenc` carries the default key id of an encrypted track.
    if let Some(at) = find(&head, b"tenc") {
        if let Some(raw) = head.get(at + 12..at + 28) {
            kid = Some(hex(raw));
        }
    }
    if let Some(at) = find(&head, b"schm") {
        if let Some(raw) = head.get(at + 8..at + 12) {
            scheme = String::from_utf8_lossy(raw).into_owned();
        }
    }
    let marked = find(&head, b"enca").is_some() || find(&head, b"encv").is_some();
    // FairPlay files carry Apple's `sinf` block and an `iviv` first-IV list.
    let fairplay = scheme == "itunes" || find(&head, b"iviv").is_some();
    if kid.is_none() && !marked && !fairplay {
        return None;
    }
    Some(Lock { kid, scheme })
}

/// Saved keys: `(key id, key)`. A line with only a key has no id and is tried
/// for every song.
#[derive(Clone, Default)]
pub struct Keys(Vec<(Option<String>, String)>);

impl Keys {
    /// Reads the window's text. Broken lines are reported, good ones kept.
    pub fn parse(text: &str) -> (Self, Vec<String>) {
        let mut list = Vec::new();
        let mut problems = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = line
                .split(|c: char| c.is_whitespace() || c == ':' || c == '=' || c == ',')
                .filter(|p| !p.is_empty())
                .collect();
            let key_of = |s: &str| {
                let s = s.trim();
                (s.len() == 32 && s.chars().all(|c| c.is_ascii_hexdigit()))
                    .then(|| s.to_ascii_lowercase())
            };
            match parts.as_slice() {
                [one] => match key_of(one) {
                    Some(key) => list.push((None, key)),
                    None => problems.push(format!("Line {}: a key must be 32 hex characters.", n + 1)),
                },
                [id, key] => match (key_of(id), key_of(key)) {
                    (Some(id), Some(key)) => list.push((Some(id), key)),
                    _ => problems.push(format!(
                        "Line {}: write the key ID and the key, both 32 hex characters.",
                        n + 1
                    )),
                },
                _ => problems.push(format!("Line {}: too many parts.", n + 1)),
            }
        }
        (Self(list), problems)
    }
    /// The key for a song, preferring the one saved for its key id.
    pub fn find(&self, kid: Option<&str>) -> Option<String> {
        if let Some(kid) = kid {
            if let Some((_, key)) = self.0.iter().find(|(id, _)| id.as_deref() == Some(kid)) {
                return Some(key.clone());
            }
        }
        self.0
            .iter()
            .find(|(id, _)| id.is_none())
            .map(|(_, key)| key.clone())
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

pub fn keys_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| super::home_dir().join("AppData/Roaming"));
    base.join("Soundloom").join("keys.txt")
}

pub fn load_keys() -> Keys {
    fs::read_to_string(keys_path())
        .map(|text| Keys::parse(&text).0)
        .unwrap_or_default()
}

/// Saves the window's text and returns the keys it held.
pub fn save_keys(text: &str) -> Result<Keys, String> {
    let path = keys_path();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("The keys couldn't be saved ({e})."))?;
    }
    fs::write(&path, text).map_err(|e| format!("The keys couldn't be saved ({e})."))?;
    Ok(Keys::parse(text).0)
}

fn unlocked_name(stem: &str) -> String {
    format!("{}-unlocked.m4a", super::web::sanitize(stem))
}

/// Decrypts `src` with `key` into `out` and proves the result plays.
pub fn unlock(src: &Path, key: &str, out: &Path) -> Result<(), String> {
    if let Some(dir) = out.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let _ = fs::remove_file(out);
    let run = super::engine()
        .args(["-v", "error", "-nostdin", "-n", "-decryption_key", key, "-i"])
        .arg(src)
        .args(["-map", "0:a:0", "-c", "copy"])
        .arg(out)
        .output()
        .map_err(|e| format!("The decryption didn't start ({e})."))?;
    if !run.status.success() {
        let _ = fs::remove_file(out);
        return Err("The key didn't unlock this song.".to_string());
    }
    if inspect(out).is_some() || fs::metadata(out).map(|m| m.len()).unwrap_or(0) < 512 {
        let _ = fs::remove_file(out);
        return Err("The key didn't unlock this song.".to_string());
    }
    // A wrong key still "copies" fine but the audio no longer decodes.
    let check = super::engine()
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(out)
        .args(["-f", "null", "-"])
        .output()
        .map_err(|e| e.to_string())?;
    if !check.status.success() || !String::from_utf8_lossy(&check.stderr).trim().is_empty() {
        let _ = fs::remove_file(out);
        return Err("The key didn't unlock this song.".to_string());
    }
    Ok(())
}

/// Turns a possibly protected song into a plain file ready for converting.
/// Returns the original path when there is nothing to unlock.
pub fn prepare(src: &Path, keys: &Keys) -> Result<PathBuf, String> {
    let Some(lock) = inspect(src) else {
        return Ok(src.to_path_buf());
    };
    let stem = src
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "song".to_string());
    let out = std::env::temp_dir()
        .join("soundloom-unlock")
        .join(unlocked_name(&stem));
    match keys.find(lock.kid.as_deref()) {
        Some(key) => unlock(src, &key, &out).map(|_| out).map_err(|e| {
            if lock.fairplay() {
                format!("{e} Apple FairPlay files (.m4p) use an older protection the built-in engine can't unwrap.")
            } else {
                format!("{e} Check the key for key ID {}.", lock.kid_label())
            }
        }),
        None if lock.fairplay() => Err(
            "This is an Apple FairPlay file (.m4p), which the built-in engine can't unwrap. Import the same song by its service link instead.".to_string(),
        ),
        None => Err(format!(
            "This song is copy-protected. Paste its key under File ▸ Decryption keys (key ID {}).",
            lock.kid_label()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KID: &str = "11223344556677889900aabbccddeeff";
    const KEY: &str = "00112233445566778899aabbccddeeff";

    fn area(tag: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("drm-test-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn protected(dir: &Path) -> PathBuf {
        let clear = dir.join("clear.m4a");
        assert!(super::super::engine()
            .args(["-v", "error", "-f", "lavfi", "-i", "sine=duration=1"])
            .args(["-c:a", "aac", "-b:a", "128k", "-y"])
            .arg(&clear)
            .status()
            .unwrap()
            .success());
        let enc = dir.join("song.m4p");
        assert!(super::super::engine()
            .args(["-v", "error", "-i"])
            .arg(&clear)
            .args([
                "-c", "copy", "-f", "mp4", "-encryption_scheme", "cenc-aes-ctr", "-encryption_key", KEY,
                "-encryption_kid", KID, "-y",
            ])
            .arg(&enc)
            .status()
            .unwrap()
            .success());
        enc
    }

    #[test]
    fn plain_files_are_not_locked() {
        let dir = area("plain");
        let clear = dir.join("tone.wav");
        assert!(super::super::engine()
            .args(["-v", "error", "-f", "lavfi", "-i", "sine=duration=0.2", "-y"])
            .arg(&clear)
            .status()
            .unwrap()
            .success());
        assert_eq!(inspect(&clear), None);
    }

    #[test]
    fn reads_the_key_id_and_scheme() {
        let dir = area("read");
        let enc = protected(&dir);
        let lock = inspect(&enc).expect("encrypted file recognised");
        assert_eq!(lock.kid.as_deref(), Some(KID));
        assert_eq!(lock.scheme, "cenc");
        assert!(!lock.fairplay());
    }

    #[test]
    fn recognises_fairplay_markers() {
        let dir = area("fairplay");
        let p = dir.join("song.m4p");
        // A `sinf`/`schm` block that names Apple's scheme, as .m4p files do.
        let mut bytes = b"\0\0\0\x14schm\0\0\0\0itunes".to_vec();
        bytes.extend_from_slice(b"\0\0\0\x10iviv");
        fs::write(&p, &bytes).unwrap();
        let lock = inspect(&p).expect("FairPlay file recognised");
        assert!(lock.fairplay());
        assert_eq!(lock.kid, None);
        assert_eq!(lock.scheme, "itun");
    }

    #[test]
    fn parses_keys_and_reports_broken_lines() {
        let (keys, problems) = Keys::parse(&format!(
            "# comment\n{KID} {KEY}\n\n{KEY}\nnot-a-key\n{KID} {KEY} extra\n"
        ));
        assert_eq!(keys.len(), 2);
        assert_eq!(problems.len(), 2);
        assert_eq!(keys.find(Some(KID)).as_deref(), Some(KEY));
        assert_eq!(keys.find(None).as_deref(), Some(KEY));
        assert_eq!(keys.find(Some("ff")), Some(KEY.to_string()));
    }

    #[test]
    fn unlocks_with_the_matching_key_only() {
        let dir = area("unlock");
        let enc = protected(&dir);
        let wrong = std::env::temp_dir().join("soundloom-drm-wrong.m4a");
        assert!(unlock(&enc, "ffeeddccbbaa99887766554433221100", &wrong).is_err());
        let out = std::env::temp_dir().join("soundloom-drm-good.m4a");
        unlock(&enc, KEY, &out).unwrap();
        assert_eq!(inspect(&out), None);
        let plain = prepare(&enc, &Keys::default()).unwrap_err();
        assert!(plain.contains("copy-protected"), "{plain}");
        let (keys, _) = Keys::parse(&format!("{KID} {KEY}"));
        assert!(prepare(&enc, &keys)
            .unwrap()
            .ends_with("song-unlocked.m4a"));
        let _ = fs::remove_dir_all(&dir);
    }
}
