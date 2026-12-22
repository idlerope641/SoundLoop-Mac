//! Remembers songs that failed to download or convert, and songs that have
//! already been converted. A later playlist link can skip what is done, and
//! the misses wait here so the person can try them again, even after a restart.

use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_FAILED: usize = 1000;
const MAX_DONE: usize = 5000;

/// A song that could not be saved, kept so it can be retried later.
#[derive(Clone, Default)]
pub struct Failed {
    pub key: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: u64,
    pub service: String,
    pub page: String,
    pub free_url: Option<(String, String)>,
    pub preview: Option<String>,
    pub art: Option<String>,
    /// The engine's last reason for giving up.
    pub why: String,
    /// How many times the song has failed.
    pub tries: u32,
    /// When it last failed, in seconds since 1970.
    pub at: u64,
}

/// A song that has been converted, so the same link does not fetch it again.
#[derive(Clone, Default)]
pub struct Done {
    pub key: String,
    pub title: String,
    pub artist: String,
    pub service: String,
    pub saved: String,
    pub at: u64,
}

#[derive(Default, Clone)]
pub struct Memory {
    pub failed: Vec<Failed>,
    pub done: Vec<Done>,
}

/// The identity of a song across links: service, cleaned title and artist.
/// Album and length are deliberately left out so a remaster or another
/// edition of the same song still counts as already converted.
pub fn key(w: &web::WebTrack) -> String {
    format!(
        "{}|{}|{}",
        w.service,
        words(&w.title),
        words(&w.artist)
    )
}

fn words(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    for c in text.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => {
                for low in c.to_lowercase() {
                    if low.is_alphanumeric() {
                        out.push(low);
                    } else if !out.ends_with(' ') {
                        out.push(' ');
                    }
                }
            }
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn path() -> PathBuf {
    settings_path().with_file_name("song-memory.json")
}

pub fn load() -> Memory {
    match fs::read_to_string(path()) {
        Ok(text) => parse(&text),
        Err(_) => Memory::default(),
    }
}

pub fn save(memory: &Memory) {
    let path = path();
    if fs::create_dir_all(path.parent().unwrap_or(Path::new("."))).is_err() {
        return;
    }
    let _ = fs::write(path, write(memory));
}

fn write(memory: &Memory) -> String {
    let done: Vec<serde_json::Value> = memory
        .done
        .iter()
        .map(|d| {
            serde_json::json!({
                "key": d.key, "title": d.title, "artist": d.artist,
                "service": d.service, "saved": d.saved, "at": d.at
            })
        })
        .collect();
    let failed: Vec<serde_json::Value> = memory
        .failed
        .iter()
        .map(|f| {
            serde_json::json!({
                "key": f.key, "title": f.title, "artist": f.artist,
                "album": f.album, "duration": f.duration, "service": f.service,
                "page": f.page,
                "free_url": f.free_url.as_ref().map(|(u, l)| vec![u, l]),
                "preview": f.preview, "art": f.art,
                "why": f.why, "tries": f.tries, "at": f.at
            })
        })
        .collect();
    serde_json::json!({ "done": done, "failed": failed }).to_string()
}

fn parse(text: &str) -> Memory {
    let mut memory = Memory::default();
    let text = text.trim_start_matches('\u{feff}');
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return memory;
    };
    let text_of = |e: &serde_json::Value, name: &str| {
        e[name].as_str().unwrap_or("").trim().to_string()
    };
    if let Some(items) = v["done"].as_array() {
        for e in items {
            let key = text_of(e, "key");
            if key.is_empty() || memory.done.iter().any(|d| d.key == key) {
                continue;
            }
            memory.done.push(Done {
                key,
                title: text_of(e, "title"),
                artist: text_of(e, "artist"),
                service: text_of(e, "service"),
                saved: text_of(e, "saved"),
                at: e["at"].as_u64().unwrap_or(0),
            });
        }
    }
    if let Some(items) = v["failed"].as_array() {
        for e in items {
            let key = text_of(e, "key");
            if key.is_empty() || memory.failed.iter().any(|f| f.key == key) {
                continue;
            }
            memory.failed.push(Failed {
                key,
                title: text_of(e, "title"),
                artist: text_of(e, "artist"),
                album: text_of(e, "album"),
                duration: e["duration"].as_u64().unwrap_or(0),
                service: text_of(e, "service"),
                page: text_of(e, "page"),
                free_url: e["free_url"]
                    .as_array()
                    .and_then(|a| Some((a.first()?.as_str()?.to_string(), a.get(1)?.as_str()?.to_string()))),
                preview: e["preview"].as_str().map(str::to_string),
                art: e["art"].as_str().map(str::to_string),
                why: text_of(e, "why"),
                tries: e["tries"].as_u64().unwrap_or(1).clamp(1, 999) as u32,
                at: e["at"].as_u64().unwrap_or(0),
            });
        }
    }
    memory.done.truncate(MAX_DONE);
    memory.failed.truncate(MAX_FAILED);
    memory
}

impl Memory {
    pub fn is_done(&self, key: &str) -> bool {
        self.done.iter().any(|d| d.key == key)
    }

    pub fn failed_entry(&self, key: &str) -> Option<&Failed> {
        self.failed.iter().find(|f| f.key == key)
    }

    /// Notes a failed attempt. Returns true when the song is new to the list.
    pub fn missed(&mut self, w: &web::WebTrack, why: &str) -> bool {
        let key = key(w);
        self.done.retain(|d| d.key != key);
        if let Some(f) = self.failed.iter_mut().find(|f| f.key == key) {
            f.why = why.to_string();
            f.tries = f.tries.saturating_add(1);
            f.at = now();
            f.page = w.page.clone();
            f.preview = w.preview.clone();
            f.art = w.art.clone();
            f.free_url = w.free_url.clone().map(|(u, l)| (u, l.to_string()));
            return false;
        }
        self.failed.insert(
            0,
            Failed {
                key,
                title: w.title.clone(),
                artist: w.artist.clone(),
                album: w.album.clone(),
                duration: w.duration,
                service: w.service.to_string(),
                page: w.page.clone(),
                free_url: w.free_url.clone().map(|(u, l)| (u, l.to_string())),
                preview: w.preview.clone(),
                art: w.art.clone(),
                why: why.to_string(),
                tries: 1,
                at: now(),
            },
        );
        self.failed.truncate(MAX_FAILED);
        true
    }

    /// Notes a saved song and clears it from the failed list.
    /// A preview-only save clears the failure but is not recorded as converted,
    /// so a pasted playlist will try that song again for a full copy.
    /// Returns true when it was on the list before.
    pub fn saved(&mut self, w: &web::WebTrack, saved: &Path, remember: bool) -> bool {
        let key = key(w);
        let was_failed = self.failed.iter().any(|f| f.key == key);
        self.failed.retain(|f| f.key != key);
        if !remember {
            return was_failed;
        }
        let saved = saved.display().to_string();
        if let Some(d) = self.done.iter_mut().find(|d| d.key == key) {
            d.saved = saved;
            d.at = now();
        } else {
            self.done.insert(
                0,
                Done {
                    key,
                    title: w.title.clone(),
                    artist: w.artist.clone(),
                    service: w.service.to_string(),
                    saved,
                    at: now(),
                },
            );
            self.done.truncate(MAX_DONE);
        }
        was_failed
    }

    /// Drops converted songs whose file has gone, so a song deleted from the
    /// folder can be fetched again. Returns how many were dropped.
    ///
    /// A record with no path, or one on a drive that is not plugged in now, is
    /// kept: only a path we can see is missing counts.
    pub fn prune_missing(&mut self) -> usize {
        let before = self.done.len();
        self.done.retain(|d| {
            if d.saved.is_empty() {
                return true;
            }
            let path = Path::new(&d.saved);
            path.is_file() || !path.parent().is_some_and(|p| p.exists())
        });
        before - self.done.len()
    }

    pub fn forget(&mut self, key: &str) {
        self.failed.retain(|f| f.key != key);
    }

    pub fn forget_all(&mut self) {
        self.failed.clear();
    }

    /// Forgets every converted song, so the whole library can be fetched again.
    pub fn forget_converted(&mut self) {
        self.done.clear();
    }

    /// Rebuilds a queue-ready song from a remembered failure.
    pub fn retry(f: &Failed) -> web::WebTrack {
        let service = SERVICES
            .iter()
            .find(|s| s.id == f.service)
            .map(|s| s.id)
            .unwrap_or("web");
        web::WebTrack {
            title: f.title.clone(),
            artist: f.artist.clone(),
            album: f.album.clone(),
            duration: f.duration,
            service,
            page: f.page.clone(),
            free_url: f.free_url.as_ref().map(|(u, l)| {
                let label = ["flac", "wav", "m4a", "ogg"]
                    .iter()
                    .find(|x| **x == l.as_str())
                    .copied()
                    .unwrap_or("mp3");
                (u.clone(), label)
            }),
            preview: f.preview.clone(),
            art: f.art.clone(),
            found: None,
            video: false,
        }
    }

    /// "today", "yesterday", "3 days ago" or a plain date.
    pub fn when(&self, at: u64) -> String {
        if at == 0 {
            return "earlier".into();
        }
        let now = now();
        let days = now.saturating_sub(at) / 86_400;
        match days {
            0 => "today".into(),
            1 => "yesterday".into(),
            n => format!("{n} days ago"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str, artist: &str) -> web::WebTrack {
        web::WebTrack::blank(
            title.into(),
            artist.into(),
            "spotify",
            format!("https://open.spotify.com/track/{title}"),
        )
    }

    #[test]
    fn key_ignores_case_brackets_and_punctuation() {
        assert_eq!(key(&song("Hello (Remastered 2020)", "Adele")), key(&song("hello", " ADELE ")));
        assert_ne!(key(&song("Hello", "Adele")), key(&song("Hello", "Lionel Richie")));
    }

    #[test]
    fn a_miss_is_remembered_and_a_later_save_clears_it() {
        let mut m = Memory::default();
        let s = song("Teardrop", "Massive Attack");
        assert!(m.missed(&s, "no source answered"));
        assert!(!m.missed(&s, "still refused"));
        assert_eq!(m.failed.len(), 1);
        assert_eq!(m.failed[0].tries, 2);
        assert_eq!(m.failed[0].why, "still refused");
        assert!(m.saved(&s, Path::new("C:/Music/Teardrop.mp3"), true));
        assert!(m.failed.is_empty());
        assert!(m.is_done(&key(&s)));
    }

    #[test]
    fn saving_twice_keeps_one_entry_and_a_retry_rebuilds_the_song() {
        let mut m = Memory::default();
        let s = song("Dreams", "Fleetwood Mac");
        m.saved(&s, Path::new("C:/Music/Dreams.mp3"), true);
        m.saved(&s, Path::new("C:/Music/Dreams.flac"), true);
        assert_eq!(m.done.len(), 1);
        assert!(m.done[0].saved.ends_with(".flac"));
        m.missed(&s, "went stale");
        let back = Memory::retry(&m.failed[0]);
        assert_eq!(back.title, "Dreams");
        assert_eq!(back.service, "spotify");
        assert!(m.failed_entry(&key(&s)).is_some());
        m.forget(&key(&s));
        assert!(m.failed.is_empty());
    }

    #[test]
    fn a_preview_clears_the_failure_but_stays_reimportable() {
        let mut m = Memory::default();
        let s = song("Windowlicker", "Aphex Twin");
        m.missed(&s, "only a preview answered");
        assert!(m.saved(&s, Path::new("C:/Music/Windowlicker.mp3"), false));
        assert!(m.failed.is_empty());
        assert!(!m.is_done(&key(&s)));
    }

    #[test]
    fn a_converted_song_whose_file_went_away_is_due_again() {
        let dir = std::env::temp_dir().join("soundloop-prune-test");
        let _ = fs::create_dir_all(&dir);
        let here = dir.join("Kept.mp3");
        let _ = fs::write(&here, b"x");
        let gone = dir.join("Gone.mp3");
        let _ = fs::remove_file(&gone);
        let mut m = Memory::default();
        m.saved(&song("Kept", "A"), &here, true);
        m.saved(&song("Gone", "B"), &gone, true);
        assert_eq!(m.done.len(), 2);
        assert_eq!(m.prune_missing(), 1);
        assert!(m.is_done(&key(&song("Kept", "A"))));
        assert!(!m.is_done(&key(&song("Gone", "B"))));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_song_on_an_unplugged_drive_stays_converted() {
        let mut m = Memory::default();
        m.saved(&song("Remote", "C"), Path::new("Q:/Nowhere/Remote.mp3"), true);
        assert_eq!(m.prune_missing(), 0);
        assert!(m.is_done(&key(&song("Remote", "C"))));
    }

    #[test]
    fn forgetting_everything_converted_makes_songs_due_again() {
        let mut m = Memory::default();
        m.saved(&song("Dreams", "Fleetwood Mac"), Path::new("C:/Music/Dreams.mp3"), true);
        m.missed(&song("Redbone", "Childish Gambino"), "HTTP 403");
        m.forget_converted();
        assert!(m.done.is_empty());
        assert_eq!(m.failed.len(), 1);
    }

    #[test]
    fn memory_round_trips_through_json() {
        let mut m = Memory::default();
        let s = song("Redbone", "Childish Gambino");
        m.missed(&s, "HTTP 403");
        m.saved(&song("Dreams", "Fleetwood Mac"), Path::new("C:/Music/Dreams.mp3"), true);
        let back = parse(&write(&m));
        assert_eq!(back.failed.len(), 1);
        assert_eq!(back.failed[0].why, "HTTP 403");
        assert_eq!(back.done.len(), 1);
        assert!(back.is_done(&key(&song("Dreams", "Fleetwood Mac"))));
        assert!(parse("not json").failed.is_empty());
    }
}
