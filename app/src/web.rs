//! Import playlists from streaming-service links and download each song
//! from a free, unprotected source. Every service keeps its own reader;
//! songs the service locks away are matched by title to a free copy.

use super::*;
use serde_json::Value;
use std::io::Write as _;

/// A command made quiet with one call, on any system: a console window is
/// stopped on Windows and nothing happens elsewhere. The helper programs are
/// started from here, so the trait lives here.
trait QuietCmd {
    fn cfg_quiet(&mut self) -> &mut Self;
}

impl QuietCmd for std::process::Command {
    fn cfg_quiet(&mut self) -> &mut Self {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            self.creation_flags(0x0800_0000);
        }
        self
    }
}

/// Marks a command already in a variable as quiet.
#[allow(dead_code)]
fn quiet(cmd: &mut std::process::Command) -> &mut std::process::Command {
    cmd.cfg_quiet()
}

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";
/// Songs one pasted link may bring in. A big playlist is read whole; this only
/// stops a runaway page.
const MAX_TRACKS: usize = 5000;

#[derive(Clone, Debug)]
pub struct WebTrack {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: u64,
    pub service: &'static str,
    pub page: String,
    /// A direct, unprotected audio stream offered by the service itself.
    pub free_url: Option<(String, &'static str)>,
    /// A short official preview the service offers openly (used as a fallback).
    pub preview: Option<String>,
    /// Cover-art image URL for the track, when the service shows one.
    pub art: Option<String>,
    /// A full copy found in a public catalogue, tried before plain searches.
    pub found: Option<Found>,
    /// Keep the picture: save the video file instead of converting to audio.
    pub video: bool,
}

/// A full copy of a song located in the open catalogues. Kept on the track so
/// "Locate all songs" can show the match and the download can go straight to it.
#[derive(Clone, Debug, Default)]
pub struct Found {
    /// Watch page of the full upload.
    pub url: String,
    pub title: String,
    /// Which catalogue located the song, in plain words.
    pub via: String,
    /// Length of the located copy, for checking the right song came back.
    pub duration: u64,
}

impl WebTrack {
    pub fn display(&self) -> String {
        if self.artist.is_empty() {
            self.title.clone()
        } else {
            format!("{} - {}", self.artist, self.title)
        }
    }
    pub fn blank(title: String, artist: String, service: &'static str, page: String) -> Self {
        WebTrack {
            title,
            artist,
            album: String::new(),
            duration: 0,
            service,
            page,
            free_url: None,
            preview: None,
            art: None,
            found: None,
            video: false,
        }
    }
}

/// The song title without parenthetical suffixes like "(Official Video)".
fn clean_title(t: &WebTrack) -> String {
    t.title
        .split(" (")
        .next()
        .unwrap_or(&t.title)
        .trim()
        .to_string()
}

/// The search text used to find a track on another service or in a catalogue.
fn track_query(t: &WebTrack) -> String {
    let title = clean_title(t);
    if t.artist.is_empty() {
        return title;
    }
    // Video titles often carry the artist already ("Adele - Hello"); don't
    // repeat it in the search text.
    if norm(&title).contains(&norm(&t.artist)) {
        title
    } else {
        format!("{} - {}", t.artist, title)
    }
}

/// Messages from the import worker thread.
pub enum ImportMsg {
    Status(String),
    Done(Result<(String, Vec<WebTrack>), String>),
}

/// A finished song: where it was saved, and whether it is only a short
/// official preview because no full copy could be reached.
pub struct Saved {
    pub path: PathBuf,
    pub preview: bool,
}

/// Messages from the download/convert worker thread.
pub enum Job {
    /// This song has just started saving, so the header can name it.
    Start(usize),
    Phase(usize, String),
    /// How far that song's save has got, 0 to 1.
    Percent(usize, f32),
    Done(usize, Result<Saved, String>),
}

// ---------------------------------------------------------------- basics

fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit('@').next()?;
    let host = host.split(':').next()?;
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// Which supported service a link belongs to ("spotify", "youtube", �?�).
pub fn service_of(url: &str) -> Option<&'static str> {
    if url.trim_start().starts_with("spotify:") {
        return Some("spotify");
    }
    let h = host_of(url)?;
    let owned = |d: &str| h == d || h.ends_with(&format!(".{d}"));
    Some(
        if h.contains("spotify.com") {
            "spotify"
        } else if h == "music.apple.com" {
            "apple"
        } else if h.contains("youtube.com") || h == "youtu.be" {
            "youtube"
        } else if owned("deezer.com") {
            "deezer"
        } else if owned("tidal.com") {
            "tidal"
        } else if h.contains("music.amazon.com") {
            "amazon"
        } else if owned("qobuz.com") {
            "qobuz"
        } else if owned("pandora.com") {
            "pandora"
        } else if owned("iheart.com") {
            "iheart"
        } else if owned("audiomack.com") {
            "audiomack"
        } else if owned("soundcloud.com") {
            "soundcloud"
        } else if owned("bandcamp.com") {
            "bandcamp"
        } else {
            return None;
        },
    )
}

fn path_segment(url: &str, key: &str) -> Option<String> {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let path = rest.split(['?', '#']).next()?;
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let i = segs.iter().position(|s| *s == key)?;
    segs.get(i + 1).map(|s| s.to_string())
}

fn query_param(url: &str, key: &str) -> Option<String> {
    let rest = url.split_once('?')?.1;
    let rest = rest.split('#').next()?;
    for pair in rest.split('&') {
        let (k, v) = pair.split_once('=')?;
        if k == key {
            return Some(percent_decode(v));
        }
    }
    None
}

pub fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn sanitize(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    let mut collapsed = String::with_capacity(out.len());
    for c in out.chars() {
        if c != ' ' || !collapsed.ends_with(' ') {
            collapsed.push(c);
        }
    }
    let s = collapsed.trim().to_string();
    if s.is_empty() {
        "song".into()
    } else {
        s.chars().take(80).collect()
    }
}

fn html_unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let end = tail.find(';').unwrap_or(1);
        let ent = &tail[1..end];
        let decoded = match ent {
            "amp" => Some("&".into()),
            "quot" => Some("\"".into()),
            "lt" => Some("<".into()),
            "gt" => Some(">".into()),
            "apos" | "#39" => Some("'".into()),
            "nbsp" => Some(" ".into()),
            e if e.len() > 2 && (e.starts_with("#x") || e.starts_with("#X")) => {
                u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32).map(|c| c.to_string())
            }
            e if e.len() > 1 && e.starts_with('#') => {
                e[1..].parse::<u32>().ok().and_then(char::from_u32).map(|c| c.to_string())
            }
            _ => None,
        };
        match decoded {
            Some(d) => {
                out.push_str(&d);
                rest = &tail[end + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn meta_content(html: &str, prop: &str) -> Option<String> {
    for hay in [
        format!("property=\"{prop}\""),
        format!("name=\"{prop}\""),
        format!("property='{prop}'"),
        format!("name='{prop}'"),
    ] {
        let Some(i) = html.find(&hay) else { continue };
        let rest = &html[i + hay.len()..];
        let Some(ci) = rest.find("content") else { continue };
        let tail = &rest[ci..];
        let Some(eq) = tail.find('=') else { continue };
        let tail = tail[eq + 1..].trim_start();
        let Some(q) = tail.chars().next() else { continue };
        if q == '"' || q == '\'' {
            let end = tail[1..].find(q)? + 1;
            let v = html_unescape(&tail[1..end]);
            if !v.trim().is_empty() {
                return Some(v);
            }
        }
    }
    None
}

/// Slices the first balanced JSON object/array after `marker` and parses it.
fn json_after(html: &str, marker: &str) -> Option<Value> {
    let i = html.find(marker)?;
    let rest = &html[i..];
    let open = rest.find('{').map(|p| (p, '{', '}')).or_else(|| rest.find('[').map(|p| (p, '[', ']')))?;
    let (start, open_c, close_c) = open;
    let bytes = rest.as_bytes();
    let mut depth = 0usize;
    let mut in_str = false;
    let mut esc = false;
    for (j, &c) in bytes.iter().enumerate().skip(start) {
        if in_str {
            if esc {
                esc = false;
            } else if c == b'\\' {
                esc = true;
            } else if c == b'"' {
                in_str = false;
            }
            continue;
        }
        match c {
            b'"' => in_str = true,
            x if x == open_c as u8 => depth += 1,
            x if x == close_c as u8 => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return serde_json::from_str(&rest[start..=j]).ok();
                }
            }
            _ => {}
        }
    }
    None
}

/// Parses every `<script>` block whose content contains `needle`.
fn script_blocks(html: &str, needle: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for chunk in html.split("<script") {
        let Some(end) = chunk.find("</script>") else { continue };
        let body = &chunk[..end];
        if !body.contains(needle) {
            continue;
        }
        if let Some(v) = json_after(body, "") {
            out.push(v);
        }
    }
    out
}

fn parse_hms(s: &str) -> u64 {
    s.split(':')
        .filter(|p| !p.is_empty())
        .fold(0u64, |acc, p| acc * 60 + p.trim().parse().unwrap_or(0))
        .min(24 * 3600)
}

fn iso_duration(s: &str) -> u64 {
    let mut secs = 0u64;
    let mut num = String::new();
    for c in s.chars() {
        match c {
            '0'..='9' => num.push(c),
            'H' => secs += num.parse().unwrap_or(0) * 3600,
            'M' => secs += num.parse().unwrap_or(0) * 60,
            'S' => secs += num.parse().unwrap_or(0),
            _ => {}
        }
        if !matches!(c, '0'..='9') {
            num.clear();
        }
    }
    secs
}

fn json_step<'a>(cur: &'a Value, key: &str) -> Option<&'a Value> {
    match cur {
        Value::Array(a) => key.parse::<usize>().ok().and_then(|i| a.get(i)),
        _ => cur.get(key),
    }
}

fn pick_text(node: &Value) -> String {
    if let Some(s) = node.as_str() {
        return s.to_string();
    }
    for path in [
        ["runs", "0", "text"].as_slice(),
        ["simpleText"].as_slice(),
        ["content"].as_slice(),
        ["text"].as_slice(),
    ] {
        let mut cur = node;
        let mut ok = true;
        for k in path {
            match json_step(cur, k) {
                Some(v) => cur = v,
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            if let Some(s) = cur.as_str() {
                return s.to_string();
            }
        }
    }
    String::new()
}

fn collect_key<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(m) => {
            for (k, val) in m {
                if k == key {
                    out.push(val);
                }
                collect_key(val, key, out);
            }
        }
        Value::Array(a) => {
            for val in a {
                collect_key(val, key, out);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------- http

/// One shared HTTP agent with Windows TLS (SChannel) wired in, so every
/// HTTPS request in the app uses the operating system's certificate store.
fn agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| {
        match native_tls::TlsConnector::new() {
            Ok(connector) => ureq::AgentBuilder::new()
                .tls_connector(std::sync::Arc::new(connector))
                .build(),
            // Without TLS the requests below fail with a clear message.
            Err(_) => ureq::AgentBuilder::new().build(),
        }
    })
}

/// Headers a real browser sends when a person opens a song page. Several
/// services turn a bare request away (403) but answer this one, because the
/// page is built for a browser and checks that the request looks like one.
fn browser_headers() -> Vec<(String, String)> {
    vec![
        (
            "Accept".to_string(),
            "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8"
                .to_string(),
        ),
        ("Sec-Fetch-Dest".to_string(), "document".to_string()),
        ("Sec-Fetch-Mode".to_string(), "navigate".to_string()),
        ("Sec-Fetch-Site".to_string(), "none".to_string()),
        ("Upgrade-Insecure-Requests".to_string(), "1".to_string()),
        (
            "sec-ch-ua".to_string(),
            "\"Chromium\";v=\"126\", \"Google Chrome\";v=\"126\"".to_string(),
        ),
        ("sec-ch-ua-platform".to_string(), "\"Windows\"".to_string()),
    ]
}

fn get_raw(url: &str, headers: &[(String, String)], browser: bool) -> Result<Vec<u8>, String> {
    let mut req = agent()
        .get(url)
        .set("User-Agent", UA)
        .set("Accept-Language", "en-US,en;q=0.9")
        .set(
            "Cookie",
            "CONSENT=YES+cb.20240101-00-p0.en+FX+000; SOCS=CAI",
        );
    if browser {
        for (k, v) in browser_headers() {
            req = req.set(&k, &v);
        }
    }
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let resp = req
        .timeout(Duration::from_secs(25))
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => {
                format!("The site answered {code}. Is the link public and correct?")
            }
            other => format!("Network problem: {other}"),
        })?;
    let mut buf = Vec::new();
    resp.into_reader()
        .take(128 * 1024 * 1024)
        .read_to_end(&mut buf)
        .map_err(|e| format!("The download was interrupted: {e}"))?;
    Ok(buf)
}

/// A request that looks like a browser opening the page. A page that still
/// turns it away is asked once more plainly, in case the service dislikes the
/// extra headers.
fn get(url: &str, headers: &[(String, String)]) -> Result<Vec<u8>, String> {
    match get_raw(url, headers, true) {
        Ok(b) => Ok(b),
        Err(first) if first.starts_with("The site answered 4") => {
            get_raw(url, headers, false).or(Err(first))
        }
        Err(e) => Err(e),
    }
}

fn get_text(url: &str) -> Result<String, String> {
    Ok(String::from_utf8_lossy(&get(url, &[])?).into_owned())
}

// ---------------------------------------------------------------- import

/// Reads the track list behind a pasted service link.
/// The short host names a phone's Share sheet produces. Those links carry no
/// song name and are not from a service the reader knows, so they are followed
/// to the real page first.
const SHORT_HOSTS: [&str; 6] = [
    "spotify.link",
    "spotify.app.link",
    "link.deezer.com",
    "deezer.page.link",
    "on.soundcloud.com",
    "tidal.link",
];

fn is_short_link(url: &str) -> bool {
    host_of(url)
        .map(|h| SHORT_HOSTS.iter().any(|s| h == *s || h.ends_with(&format!(".{s}"))))
        .unwrap_or(false)
}

/// Follows a short share link to the real song page. ureq stops after the
/// page's own answer, so the final address is read off the response.
fn expand_link(url: &str) -> String {
    if !is_short_link(url) {
        return url.to_string();
    }
    let attempt = || -> Result<String, String> {
        let mut req = agent()
            .get(url)
            .set("User-Agent", UA)
            .set("Accept-Language", "en-US,en;q=0.9");
        for (k, v) in browser_headers() {
            req = req.set(&k, &v);
        }
        let resp = req
            .timeout(Duration::from_secs(20))
            .call()
            .map_err(|e| e.to_string())?;
        Ok(resp.get_url().to_string())
    };
    attempt().unwrap_or_else(|_| url.to_string())
}

pub fn fetch_import(url: &str) -> Result<(String, Vec<WebTrack>), String> {
    let expanded = expand_link(url);
    let url = expanded.as_str();
    let service = service_of(url).ok_or(
        "That link isn't from a supported music service. Paste a link from Spotify, Apple Music, YouTube (Music), Amazon Music, TIDAL, Deezer, SoundCloud, Qobuz, Pandora, iHeartRadio, Audiomack or Bandcamp.",
    )?;
    match service {
        "spotify" => spotify_import(url),
        "apple" => apple_import(url),
        "youtube" => youtube_import(url),
        "deezer" => deezer_import(url),
        "bandcamp" => bandcamp_import(url),
        "soundcloud" => soundcloud_import(url),
        other => og_single(url, other),
    }
}

fn capped(mut tracks: Vec<WebTrack>) -> Vec<WebTrack> {
    tracks.truncate(MAX_TRACKS);
    tracks
}

/// True when the typed text is meant as a link rather than a song name.
pub fn looks_like_link(text: &str) -> bool {
    let s = text.trim();
    let lower = s.to_ascii_lowercase();
    lower.starts_with("spotify:")
        || s.contains("://")
        || (!s.contains(char::is_whitespace) && s.contains('.'))
}

/// Builds one song from a song link or from typed words ("Artist - Title").
/// A song link is read with the normal reader and only its first song kept.
/// Typed words are placed in Apple's open catalogue, which supplies the exact
/// title, artist, album, length and cover; the download then looks for a full
/// copy and falls back to the official preview when only that exists.
pub fn find_one(text: &str) -> Result<WebTrack, String> {
    let expanded = expand_link(text.trim());
    let raw = expanded.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    if raw.is_empty() {
        return Err("Type a song name, or paste a link to it.".into());
    }
    if looks_like_link(raw) {
        let (_, mut tracks) = fetch_import(raw)?;
        return tracks
            .drain(..)
            .next()
            .ok_or_else(|| "That link held no song.".to_string());
    }
    let (artist, title) = raw
        .split_once(" - ")
        .map(|(a, t)| (a.trim(), t.trim()))
        .filter(|(a, t)| !a.is_empty() && !t.is_empty())
        .unwrap_or(("", raw));
    let query = if artist.is_empty() {
        title.to_string()
    } else {
        format!("{artist} {title}")
    };
    let found = itunes_lookup(title, &query).ok_or(
        "No song by that name turned up in the open catalogues. Check the spelling, or paste a song link.",
    )?;
    let found_title = found["trackName"].as_str().unwrap_or(title).trim().to_string();
    if found_title.is_empty() {
        return Err("No song by that name turned up in the open catalogues.".into());
    }
    let page = found["trackViewUrl"]
        .as_str()
        .map(clean_itunes_url)
        .unwrap_or_default();
    let mut t = WebTrack::blank(
        found_title,
        found["artistName"]
            .as_str()
            .unwrap_or("")
            .trim()
            .to_string(),
        "song",
        page,
    );
    t.album = found["collectionName"].as_str().unwrap_or("").to_string();
    t.duration = found["trackTimeMillis"].as_u64().unwrap_or(0) / 1000;
    t.art = found["artworkUrl100"]
        .as_str()
        .map(|u| u.replace("100x100bb", "1000x1000bb"));
    t.preview = found["previewUrl"].as_str().map(|s| s.to_string());
    Ok(t)
}

// -- spotify

fn parse_spotify_track(t: &Value, service: &'static str, fallback_page: &str) -> Option<WebTrack> {
    let title = t["name"].as_str()?.trim().to_string();
    if title.is_empty() {
        return None;
    }
    let artist = t["artists"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(|a| a["name"].as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let page = t["external_urls"]["spotify"]
        .as_str()
        .or_else(|| t["external_urls"]["external_urls"].as_str())
        .unwrap_or(fallback_page)
        .to_string();
    Some(WebTrack {
        title,
        artist,
        album: t["album"]["name"].as_str().unwrap_or("").to_string(),
        duration: t["duration_ms"].as_u64().unwrap_or(0) / 1000,
        service,
        page,
        free_url: None,
        preview: None,
        art: t["album"]["images"][0]["url"].as_str().map(|s| s.to_string()),
        found: None,
        video: false,
        })
}

fn parse_spotify(v: &Value, kind: &str) -> Result<(String, Vec<WebTrack>), String> {
    if let Some(msg) = v["error"]["message"].as_str() {
        return Err(format!("Spotify said: {msg}"));
    }
    let mut tracks = Vec::new();
    let mut name = match kind {
        "album" => v["name"].as_str().unwrap_or("Spotify album"),
        "track" => v["name"].as_str().unwrap_or("Spotify track"),
        _ => v["name"].as_str().unwrap_or("Spotify playlist"),
    }
    .to_string();
    match kind {
        "track" => {
            if let Some(t) = parse_spotify_track(v, "spotify", "") {
                name = t.title.clone();
                tracks.push(t);
            }
        }
        "album" => {
            let album_artist = v["artists"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(|a| a["name"].as_str())
                .unwrap_or("")
                .to_string();
            if let Some(items) = v["tracks"]["items"].as_array() {
                for t in items {
                    let id = t["id"].as_str().unwrap_or_default();
                    let page = format!("https://open.spotify.com/track/{id}");
                    if let Some(mut w) = parse_spotify_track(t, "spotify", &page) {
                        if w.artist.is_empty() {
                            w.artist = album_artist.clone();
                        }
                        w.album = name.clone();
                        tracks.push(w);
                    }
                }
            }
        }
        _ => {
            if let Some(items) = v["tracks"]["items"].as_array() {
                for item in items {
                    if let Some(t) = parse_spotify_track(&item["track"], "spotify", "") {
                        tracks.push(t);
                    }
                }
            }
        }
    }
    if tracks.is_empty() {
        return Err("Spotify answered, but the link holds no songs. Private playlists need to be public first.".into());
    }
    Ok((name, capped(tracks)))
}

fn spotify_import(url: &str) -> Result<(String, Vec<WebTrack>), String> {
    let kind = ["playlist", "album", "track"]
        .into_iter()
        .find_map(|k| path_segment(url, k).map(|id| (k, id)))
        .ok_or("Spotify links need to point at a playlist, album or track.")?;
    match spotify_api_import(&kind.0, &kind.1) {
        Ok(res) => Ok(res),
        Err(api_err) => spotify_embed_import(&kind.0, &kind.1)
            .map_err(|e| format!("{api_err} The public Spotify page answered: {e}")),
    }
}

fn find_entity_name(v: &Value, kind: &str) -> Option<String> {
    match v {
        Value::Object(m) => {
            if m.get("type").and_then(|t| t.as_str()) == Some(kind) {
                if let Some(Value::String(n)) = m.get("name") {
                    let n = n.trim();
                    if !n.is_empty() {
                        return Some(n.to_string());
                    }
                }
            }
            for val in m.values() {
                if let Some(n) = find_entity_name(val, kind) {
                    return Some(n);
                }
            }
            None
        }
        Value::Array(a) => a.iter().find_map(|x| find_entity_name(x, kind)),
        _ => None,
    }
}

fn parse_spotify_embed_track(t: &Value) -> Option<WebTrack> {
    let title = t["title"].as_str()?.trim().to_string();
    if title.is_empty() {
        return None;
    }
    let uri = t["uri"].as_str().unwrap_or("");
    let tid = uri.rsplit(':').next().unwrap_or("");
    let page = if tid.len() == 22 {
        format!("https://open.spotify.com/track/{tid}")
    } else {
        String::new()
    };
    Some(WebTrack {
        title,
        artist: t["subtitle"]
            .as_str()
            .unwrap_or("")
            .replace('\u{00a0}', " ")
            .trim()
            .to_string(),
        album: String::new(),
        duration: t["duration"].as_u64().unwrap_or(0) / 1000,
        service: "spotify",
        page,
        free_url: None,
        preview: t["audioPreview"]["url"].as_str().map(|s| s.to_string()),
        art: None,
        found: None,
    video: false,
    })
}

/// A single track's own record on the public embed page. A one-song page has
/// no list, only this record, which is what a pasted song link leads to.
fn parse_spotify_embed_entity(data: &Value) -> Option<WebTrack> {
    let e = &data["props"]["pageProps"]["state"]["data"]["entity"];
    if e["type"].as_str() != Some("track") {
        return None;
    }
    let title = e["title"].as_str().unwrap_or("").trim().to_string();
    if title.is_empty() {
        return None;
    }
    let artist = e["artists"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x["name"].as_str())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    let tid = e["id"].as_str().unwrap_or("");
    let page = if tid.len() == 22 {
        format!("https://open.spotify.com/track/{tid}")
    } else {
        String::new()
    };
    let mut w = WebTrack::blank(title, artist, "spotify", page);
    w.duration = e["duration"].as_u64().unwrap_or(0) / 1000;
    w.preview = e["audioPreview"]["url"].as_str().map(|s| s.to_string());
    w.art = e["visualIdentity"]["image"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(|i| i["url"].as_str())
        .map(|s| s.to_string());
    Some(w)
}

/// Reads the public embed page, which carries the track list without sign-in.
fn spotify_embed_import(kind: &str, id: &str) -> Result<(String, Vec<WebTrack>), String> {
    let html = get_text(&format!("https://open.spotify.com/embed/{kind}/{id}"))?;
    let data = json_after(&html, "__NEXT_DATA__")
        .ok_or("the page didn't include its track data.")?;
    let mut lists = Vec::new();
    collect_key(&data, "trackList", &mut lists);
    let mut tracks = Vec::new();
    for (n, list) in lists.iter().enumerate() {
        if let Some(items) = list.as_array() {
            for t in items {
                if let Some(w) = parse_spotify_embed_track(t) {
                    // One list may repeat a song on purpose, so repeats are
                    // kept. A later list is a second read of the same page and
                    // is merged instead, so nothing is listed twice.
                    let again = n > 0
                        && tracks
                            .iter()
                            .any(|x: &WebTrack| x.title == w.title && x.artist == w.artist);
                    if !again {
                        tracks.push(w);
                    }
                }
            }
        }
    }
    if tracks.is_empty() && kind == "track" {
        if let Some(w) = parse_spotify_embed_entity(&data) {
            tracks.push(w);
        }
    }
    if tracks.is_empty() {
        return Err("it holds no readable tracks.".into());
    }
    // The public page only lists the first 50 songs. The same page hands out an
    // anonymous session, which reads the rest of the list a page at a time.
    if let Some(token) = data["props"]["pageProps"]["state"]["settings"]["session"]["accessToken"]
        .as_str()
    {
        // A refused full list still leaves the 50 songs already read above.
        let _ = spotify_rest_of_list(token, kind, id, &mut tracks);
    }
    if kind == "album" {
        let mut arts = Vec::new();
        collect_key(&data, "coverArt", &mut arts);
        let art = arts
            .first()
            .and_then(|a| a["sources"][0]["url"].as_str())
            .map(|s| s.to_string());
        for t in &mut tracks {
            t.art = art.clone();
        }
    }
    let name = find_entity_name(&data, kind)
        .unwrap_or_else(|| match kind {
            "album" => "Spotify album".into(),
            "track" => tracks[0].title.clone(),
            _ => "Spotify playlist".into(),
        });
    Ok((name, capped(tracks)))
}

struct SpotifyPage {
    total: usize,
    tracks: Vec<WebTrack>,
}

fn parse_spotify_content(item: &Value) -> Option<WebTrack> {
    let d = &item["data"];
    if d["__typename"].as_str() != Some("Track") {
        return None;
    }
    let title = d["name"].as_str()?.trim().to_string();
    if title.is_empty() {
        return None;
    }
    let uri = d["uri"].as_str().unwrap_or("");
    let tid = uri.rsplit(':').next().unwrap_or("");
    let page = if tid.len() == 22 {
        format!("https://open.spotify.com/track/{tid}")
    } else {
        String::new()
    };
    let artist = d["artists"]["items"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x["profile"]["name"].as_str())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    Some(WebTrack {
        title,
        artist,
        album: d["albumOfTrack"]["name"].as_str().unwrap_or("").to_string(),
        duration: d["trackDuration"]["totalMilliseconds"]
            .as_u64()
            .unwrap_or(0)
            / 1000,
        service: "spotify",
        page,
        free_url: None,
        preview: None,
        art: d["albumOfTrack"]["coverArt"]["sources"]
            .as_array()
            .and_then(|s| s.last())
            .and_then(|s| s["url"].as_str())
            .map(|s| s.to_string()),
        found: None,
    video: false,
    })
}

/// Read one page of the list from the address the public page itself uses.
fn spotify_contents_page(
    token: &str,
    uri: &str,
    offset: usize,
    limit: usize,
) -> Result<SpotifyPage, String> {
    // The public page's own read of the list; it answers with the whole list
    // once a session says who is asking.
    const HASH: &str = "9d10e82a075b6d371a5a8161fc8b1b802ca55971d52bb79d127a0251a432c57e";
    let variables = serde_json::json!({ "uri": uri, "offset": offset, "limit": limit }).to_string();
    let extensions =
        serde_json::json!({ "persistedQuery": { "version": 1, "sha256Hash": HASH } }).to_string();
    let url = format!(
        "https://api-partner.spotify.com/pathfinder/v1/query?operationName=fetchPlaylistContents&variables={}&extensions={}",
        urlencode(&variables),
        urlencode(&extensions)
    );
    let headers = vec![
        ("Authorization".to_string(), format!("Bearer {token}")),
        ("Origin".to_string(), "https://open.spotify.com".to_string()),
        ("app-platform".to_string(), "WebPlayer".to_string()),
    ];
    let bytes = get(&url, &headers)?;
    let v: Value = serde_json::from_slice(&bytes)
        .map_err(|e| format!("Spotify sent unreadable data: {e}"))?;
    let content = &v["data"]["playlistV2"]["content"];
    let total = content["totalCount"].as_u64().unwrap_or(0) as usize;
    let mut tracks = Vec::new();
    if let Some(items) = content["items"].as_array() {
        for item in items {
            if let Some(w) = parse_spotify_content(&item["itemV2"]) {
                tracks.push(w);
            }
        }
    }
    if tracks.is_empty()
        && v["errors"]
            .as_array()
            .is_some_and(|e| !e.is_empty())
    {
        return Err("Spotify's full list didn't answer.".into());
    }
    Ok(SpotifyPage { total, tracks })
}

/// The public page stops at 50 songs; this walks the rest of the list so a
/// long playlist arrives whole.
fn spotify_rest_of_list(
    token: &str,
    kind: &str,
    id: &str,
    tracks: &mut Vec<WebTrack>,
) -> Result<(), String> {
    if kind == "track" {
        return Ok(());
    }
    let uri = format!("spotify:{kind}:{id}");
    let mut offset = 0usize;
    let mut total = 0usize;
    let mut rounds = 0;
    // A page that comes back empty is stepped over rather than ending the walk,
    // because Spotify sometimes leaves a gap in the middle of a long list.
    let mut empties = 0;
    while (total == 0 || offset < total) && tracks.len() < MAX_TRACKS && empties < 4 {
        rounds += 1;
        if rounds > MAX_TRACKS / 100 + 20 {
            break;
        }
        let page = spotify_contents_page(token, &uri, offset, 100)?;
        total = total.max(page.total);
        if page.tracks.is_empty() {
            empties += 1;
            offset += 100;
            continue;
        }
        empties = 0;
        for w in page.tracks {
            // The first 50 came from the same list: fill in what the summary
            // page leaves out instead of adding them twice.
            if let Some(old) = tracks.iter_mut().find(|x| !w.page.is_empty() && x.page == w.page) {
                if old.album.is_empty() {
                    old.album = w.album;
                }
                if old.art.is_none() {
                    old.art = w.art;
                }
                if old.duration == 0 {
                    old.duration = w.duration;
                }
                if old.artist.is_empty() {
                    old.artist = w.artist;
                }
            } else {
                tracks.push(w);
            }
        }
        offset += 100;
    }
    Ok(())
}

fn spotify_api_import(kind: &str, id: &str) -> Result<(String, Vec<WebTrack>), String> {
    let token_page = get_text(
        "https://open.spotify.com/get_access_token?reason=transport&productType=embed",
    )?;
    let token = serde_json::from_str::<Value>(&token_page)
        .ok()
        .and_then(|v| v["accessToken"].as_str().map(|s| s.to_string()))
        .ok_or("Spotify's visitor token wasn't offered,")?;
    let bearer = format!("Bearer {token}");
    let headers = vec![("Authorization".to_string(), bearer)];
    let api = |path: &str| -> Result<Value, String> {
        let bytes = get(
            &format!("https://api.spotify.com/v1{path}"),
            &headers,
        )?;
        serde_json::from_slice(&bytes).map_err(|e| format!("Spotify sent unreadable data: {e}"))
    };
    match kind {
        "track" => parse_spotify(&api(&format!("/tracks/{id}"))?, "track"),
        "album" => parse_spotify(&api(&format!("/albums/{id}"))?, "album"),
        _ => {
            let list = parse_spotify(
                &api(&format!("/playlists/{id}?fields=items(track(name,artists,album(name),duration_ms,external_urls)),tracks.total"))?,
                "playlist",
            );
            let mut list = match list {
                Ok(l) => l,
                Err(e) => return Err(e),
            };
            // Older pages: items live directly under "items"; the fields query
            // nests them under tracks.items, which parse_spotify already walks.
            let total = api(&format!("/playlists/{id}?fields=tracks.total"))?
                ["tracks"]["total"]
                .as_u64()
                .unwrap_or(0) as usize;
            let mut tracks = list.1;
            let mut offset = tracks.len();
            while offset < total.min(MAX_TRACKS) {
                let page = api(&format!(
                    "/playlists/{id}/tracks?limit=100&offset={offset}",
                ))?;
                let items = page["items"].as_array().cloned().unwrap_or_default();
                if items.is_empty() {
                    break;
                }
                for item in &items {
                    if let Some(t) = parse_spotify_track(&item["track"], "spotify", "") {
                        tracks.push(t);
                    }
                }
                offset += items.len();
                if items.len() < 100 {
                    break;
                }
            }
            list.1 = capped(tracks);
            Ok(list)
        }
    }
}

// -- apple music

fn collect_apple(v: &Value, page: &str, out: &mut Vec<WebTrack>) {
    match v {
        Value::Object(m) => {
            let is_track = m.get("kind").and_then(|k| k.as_str()) == Some("track")
                || m.get("durationMillis").and_then(|d| d.as_u64()).is_some()
                || m.get("durationInMillis").and_then(|d| d.as_u64()).is_some();
            if is_track {
                if let Some(Value::String(title)) = m.get("name") {
                    let title = title.trim().to_string();
                    let artist = m
                        .get("artistName")
                        .and_then(|a| a.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    let dur = m
                        .get("durationMillis")
                        .or_else(|| m.get("durationInMillis"))
                        .and_then(|d| d.as_u64())
                        .unwrap_or(0)
                        / 1000;
                    let tpage = m
                        .get("url")
                        .and_then(|u| u.as_str())
                        .unwrap_or(page)
                        .to_string();
                    let art = m
                        .get("artwork")
                        .and_then(|a| a["url"].as_str())
                        .map(|u| {
                            u.replace("{w}x{h}", "1000x1000")
                                .replace("100x100bb.jpg", "1000x1000bb.jpg")
                        })
                        .or_else(|| {
                            m.get("artworkUrl100")
                                .and_then(|a| a.as_str())
                                .map(|u| u.replace("100x100bb.jpg", "1000x1000bb.jpg"))
                        });
                    if !title.is_empty()
                        && !out
                            .iter()
                            .any(|t| t.title == title && t.artist == artist)
                    {
                        out.push(WebTrack {
                            title,
                            artist,
                            album: m
                                .get("albumName")
                                .or_else(|| m.get("collectionName"))
                                .and_then(|a| a.as_str())
                                .unwrap_or("")
                                .to_string(),
                            duration: dur,
                            service: "apple",
                            page: tpage,
                            free_url: None,
                            preview: None,
                            art,
                            found: None,
                        video: false,
                        });
                    }
                                }
            }
            for val in m.values() {
                collect_apple(val, page, out);
            }
        }
        Value::Array(a) => {
            for val in a {
                collect_apple(val, page, out);
            }
        }
        _ => {}
    }
}

fn parse_apple(v: &Value, page: &str) -> Vec<WebTrack> {
    let mut out = Vec::new();
    collect_apple(v, page, &mut out);
    out
}

fn apple_import(url: &str) -> Result<(String, Vec<WebTrack>), String> {
    let html = get_text(url).map_err(|_| "Apple Music didn't answer. Check the link and your internet connection.".to_string())?;
    let mut tracks = Vec::new();
    if let Some(v) = json_after(&html, "serialized-server-data") {
        tracks = parse_apple(&v, url);
    }
    if tracks.is_empty() {
        for v in script_blocks(&html, "durationInMillis") {
            tracks.extend(parse_apple(&v, url));
        }
    }
    if tracks.is_empty() {
        if let Some(v) = json_after(&html, "shoebox-media-api-cache-apps") {
            tracks = parse_apple(&v, url);
        }
    }
    let raw_name = meta_content(&html, "og:title")
        .unwrap_or_else(|| "Apple Music".to_string());
    let name = raw_name
        .split(" | ")
        .next()
        .unwrap_or("Apple Music")
        .trim()
        .to_string();
    if tracks.is_empty() {
        let single = og_single(url, "apple").map(|(_, mut t)| {
            if let Some(first) = t.first_mut() {
                first.album = name.clone();
            }
            t
        });
        match single {
            Ok(t) => return Ok((name, t)),
            Err(_) => {
                return Err("Apple Music didn't expose this page's track list. Albums and playlists usually work; check the link opens in a browser.".into())
            }
        }
    }
    Ok((name, capped(tracks)))
}

// -- deezer

fn parse_deezer(v: &Value, kind: &str, url: &str) -> Result<(String, Vec<WebTrack>), String> {
    if let Some(err) = v["error"].as_object() {
        if !err.is_empty() {
            let msg = err
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("unknown error");
            return Err(format!("Deezer said: {msg}"));
        }
    }
    let mut tracks = Vec::new();
    let name = v["title"].as_str().unwrap_or("Deezer").to_string();
    let sources: Vec<&Value> = match kind {
        "track" => vec![v],
        "album" => v["tracks"]["data"].as_array().map(|a| a.iter().collect()).unwrap_or_default(),
        _ => v["tracks"]["data"].as_array().map(|a| a.iter().collect()).unwrap_or_default(),
    };
    let album = if kind == "playlist" { String::new() } else { name.clone() };
    for t in sources {
        if let Some(w) = deezer_track(t, url, &album) {
            tracks.push(w);
        }
    }
    if tracks.is_empty() {
        return Err("Deezer answered, but the link holds no songs.".into());
    }
    Ok((name, capped(tracks)))
}

/// One song out of a Deezer answer.
fn deezer_track(t: &Value, _url: &str, album: &str) -> Option<WebTrack> {
    let title = t["title"].as_str().unwrap_or("").trim().to_string();
    if title.is_empty() {
        return None;
    }
    let id = t["id"].as_u64().unwrap_or(0);
    if id == 0 {
        return None;
    }
    let artist = t["artist"]["name"]
        .as_str()
        .map(|a| a.trim().to_string())
        .unwrap_or_default();
    Some(WebTrack {
        album: t["album"]["title"].as_str().unwrap_or(album).to_string(),
        duration: t["duration"].as_u64().unwrap_or(0),
        free_url: None,
        preview: t["preview"].as_str().map(|p| p.to_string()),
        title,
        artist,
        service: "deezer",
        page: format!("https://www.deezer.com/track/{id}"),
        art: t["album"]["cover_xl"]
            .as_str()
            .or_else(|| t["album"]["cover_big"].as_str())
            .map(|s| s.to_string()),
        found: None,
    video: false,
    })
}

fn deezer_import(url: &str) -> Result<(String, Vec<WebTrack>), String> {
    let kind = ["playlist", "album", "track"]
        .into_iter()
        .find_map(|k| path_segment(url, k).map(|id| (k, id)))
        .ok_or("Deezer links need to point at a playlist, album or track.")?;
    let limit = if kind.0 == "playlist" { "300" } else { "0" };
    let text = get_text(&format!(
        "https://api.deezer.com/{}/{}?limit={limit}",
        kind.0, kind.1
    ))
    .map_err(|_| "Deezer didn't answer. Check the link and your internet connection.".to_string())?;
    let v: Value =
        serde_json::from_str(&text).map_err(|e| format!("Deezer sent unreadable data: {e}"))?;
    let (name, mut tracks) = parse_deezer(&v, kind.0, url)?;
    // One answer holds at most 300 songs, so a longer playlist needs the rest
    // asked for a page at a time.
    if kind.0 == "playlist" {
        let total = v["tracks"]["total"].as_u64().unwrap_or(0) as usize;
        while tracks.len() < total.min(MAX_TRACKS) {
            let text = get_text(&format!(
                "https://api.deezer.com/playlist/{}?limit=300&index={}",
                kind.1,
                tracks.len()
            ))
            .map_err(|_| "Deezer stopped answering part way down the list.".to_string())?;
            let Ok(more) = serde_json::from_str::<Value>(&text) else { break };
            let Some(items) = more["tracks"]["data"].as_array() else { break };
            if items.is_empty() {
                break;
            }
            let before = tracks.len();
            for t in items {
                if let Some(w) = deezer_track(t, url, "") {
                    tracks.push(w);
                }
            }
            if tracks.len() == before {
                break;
            }
        }
    }
    tracks.truncate(MAX_TRACKS);
    Ok((name, tracks))
}

// -- youtube

fn parse_youtube_track(r: &Value) -> Option<(String, String, u64, String)> {
    let vid = r["videoId"].as_str()?.to_string();
    if vid.len() != 11 {
        return None;
    }
    let title = pick_text(&r["title"]).trim().to_string();
    if title.is_empty() || title == "[Private video]" || title == "[Deleted video]" {
        return None;
    }
    let artist = [pick_text(&r["shortBylineText"]), pick_text(&r["ownerText"]), pick_text(&r["longBylineText"])]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or_default()
        .trim()
        .trim_end_matches(" - Topic")
        .to_string();
    let duration = r["lengthSeconds"]
        .as_u64()
        .or_else(|| r["lengthSeconds"].as_str().and_then(|s| s.parse().ok()))
        .unwrap_or_else(|| parse_hms(&pick_text(&r["lengthText"])));
    Some((
        title,
        artist,
        duration,
        format!("https://www.youtube.com/watch?v={vid}"),
    ))
}

fn parse_youtube_playlist(data: &Value, _list: &str) -> (String, Vec<WebTrack>) {
    let mut renderers = Vec::new();
    collect_key(data, "playlistVideoRenderer", &mut renderers);
    let mut name = String::new();
    let mut headers = Vec::new();
    collect_key(data, "playlistHeaderRenderer", &mut headers);
    if let Some(h) = headers.first() {
        name = pick_text(&h["title"]);
    }
    if name.is_empty() {
        let mut titles = Vec::new();
        collect_key(data, "playlistTitleNode", &mut titles);
        if let Some(t) = titles.first() {
            name = pick_text(t);
        }
    }
    if name.is_empty() {
        name = "YouTube playlist".to_string();
    }
    let mut tracks = Vec::new();
    for r in renderers {
        // The same video may appear twice on purpose, so no de-duplication.
        if let Some((title, artist, duration, page)) = parse_youtube_track(r) {
            tracks.push(WebTrack {
                title,
                artist,
                album: String::new(),
                duration,
                service: "youtube",
                page,
                free_url: None,
                preview: None,
                art: best_thumb(&r["thumbnail"]),
                found: None,
            video: false,
            });
        }
        }
    (name, tracks)
}

/// The largest thumbnail YouTube offers for a video.
fn best_thumb(v: &Value) -> Option<String> {
    v["thumbnails"]
        .as_array()
        .and_then(|a| a.last())
        .and_then(|t| t["url"].as_str())
        .map(|s| s.to_string())
}

fn yt_json(html: &str, key: &str) -> Option<Value> {
    for marker in [
        format!("var {key} = "),
        format!("{key} = "),
        format!("window[\"{key}\"] = "),
    ] {
        if let Some(v) = json_after(html, &marker) {
            return Some(v);
        }
    }
    None
}

fn parse_youtube_video(v: &Value, vid: &str) -> Result<WebTrack, String> {
    let status = v["playabilityStatus"]["status"].as_str().unwrap_or("OK");
    if status == "LOGIN_REQUIRED" || status == "UNPLAYABLE" {
        return Err("This video can't be read (it may be private, age-restricted or region-locked).".into());
    }
    let d = &v["videoDetails"];
    let title = d["title"].as_str().unwrap_or("").trim().to_string();
    if title.is_empty() {
        return Err("YouTube's page didn't contain the video details.".into());
    }
    Ok(WebTrack {
        title,
        artist: d["author"].as_str().unwrap_or("").trim_end_matches(" - Topic").to_string(),
        album: String::new(),
        duration: d["lengthSeconds"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0),
        service: "youtube",
        page: format!("https://www.youtube.com/watch?v={vid}"),
        free_url: None,
        preview: None,
        art: best_thumb(&d["thumbnail"]),
        found: None,
    video: false,
    })
}

fn youtube_import(url: &str) -> Result<(String, Vec<WebTrack>), String> {
    if let Some(list) = query_param(url, "list") {
        let page = get_text(&format!(
            "https://www.youtube.com/playlist?list={list}&hl=en"
        ))
        .map_err(|_| "YouTube didn't answer. Check the link and your internet connection.".to_string())?;
        if let Some(data) = yt_json(&page, "ytInitialData") {
            let (name, tracks) = parse_youtube_playlist(&data, &list);
            if !tracks.is_empty() {
                return Ok((name, capped(tracks)));
            }
        }
    }
    if let Some(vid) = query_param(url, "v").or_else(|| {
        host_of(url)
            .is_some_and(|h| h == "youtu.be")
            .then(|| {
                url.split_once("://")
                    .map(|(_, r)| r)
                    .unwrap_or(url)
                    .split(['/', '?', '#'])
                    .nth(1)
                    .map(|s| s.to_string())
            })
            .flatten()
    }) {
        if vid.len() == 11 {
            let page = get_text(&format!(
                "https://www.youtube.com/watch?v={vid}&hl=en&bpctr=9999999999"
            ))?;
            let v = yt_json(&page, "ytInitialPlayerResponse")
                .ok_or("YouTube's page didn't contain the video data.")?;
            let t = parse_youtube_video(&v, &vid)?;
            let name = t.title.clone();
            return Ok((name, vec![t]));
        }
    }
    Err("YouTube links need a video (?v=�?�) or playlist (?list=�?�).".into())
}

fn parse_youtube_results(data: &Value) -> Option<String> {
    let mut renderers = Vec::new();
    collect_key(data, "videoRenderer", &mut renderers);
    for r in renderers {
        if r["videoId"].as_str().is_none() {
            continue;
        }
        if pick_text(&r["lengthText"]).is_empty() {
            continue; // live streams and upcoming videos
        }
        if let Some(id) = r["videoId"].as_str() {
            return Some(id.to_string());
        }
    }
    None
}

fn youtube_search_first(query: &str) -> Result<String, String> {
    let page = get_text(&format!(
        "https://www.youtube.com/results?search_query={}&hl=en&sp=EgIQAQ%253D%253D",
        urlencode(query)
    ))?;
    let data =
        yt_json(&page, "ytInitialData").ok_or("YouTube's search page couldn't be read.")?;
    parse_youtube_results(&data).ok_or_else(|| "No matching video turned up in the search.".to_string())
}

// -- bandcamp

fn attr_json(html: &str, attr: &str) -> Option<Value> {
    let i = html.find(attr)?;
    let rest = &html[i..];
    let eq = rest.find('=')?;
    let rest = rest[eq + 1..].trim_start();
    let q = rest.chars().next()?;
    if q != '"' && q != '\'' {
        return None;
    }
    let end = rest[1..].find(q)? + 1;
    serde_json::from_str(&html_unescape(&rest[1..end])).ok()
}

fn parse_bandcamp(v: &Value, page: &str) -> Result<(String, Vec<WebTrack>), String> {
    let album_artist = v["artist"].as_str().unwrap_or("").trim().to_string();
    let album = v["current"]["title"]
        .as_str()
        .or_else(|| v["title"].as_str())
        .unwrap_or("Bandcamp album")
        .trim()
        .to_string();
    let items = v["trackinfo"]
        .as_array()
        .ok_or("The Bandcamp page didn't contain its track list.")?;
    let mut tracks = Vec::new();
    for t in items {
        let title = t["title"].as_str().unwrap_or("").trim().to_string();
        if title.is_empty() {
            continue;
        }
        let artist = t["artist"]
            .as_str()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| album_artist.clone());
        let duration = t["duration"].as_f64().map(|d| d.round() as u64).unwrap_or(0);
        let free_url = t["file"]["mp3-128"]
            .as_str()
            .map(|u| (u.to_string(), "mp3"));
        let art = v["art"]
            .as_str()
            .map(|u| {
                if u.starts_with("//") {
                    format!("https:{u}")
                                } else {
                    u.to_string()
                }
            });
        tracks.push(WebTrack {
            title,
            artist,
            album: album.clone(),
            duration,
            service: "bandcamp",
            page: page.to_string(),
            free_url,
            preview: None,
            art,
            found: None,
                    video: false,
                    });
    }
    if tracks.is_empty() {
        return Err("The Bandcamp page has no streamable tracks.".into());
    }
    Ok((album, tracks))
}

fn bandcamp_import(url: &str) -> Result<(String, Vec<WebTrack>), String> {
    let html = get_text(url).map_err(|_| "Bandcamp didn't answer. Check the link and your internet connection.".to_string())?;
    let v = attr_json(&html, "data-tralbum")
        .ok_or("The Bandcamp page didn't contain its track data.")?;
    parse_bandcamp(&v, url)
}

// -- soundcloud (schema.org data embedded in the page)

fn collect_recordings(v: &Value, service: &'static str, page: &str, out: &mut Vec<WebTrack>) {
    match v {
        Value::Object(m) => {
            let kind = m.get("@type").and_then(|t| t.as_str()).unwrap_or("");
            if kind == "MusicRecording" {
                if let Some(Value::String(title)) = m.get("name") {
                    let title = title.trim().to_string();
                    let artist = match m.get("byArtist") {
                        Some(Value::String(s)) => s.clone(),
                        Some(Value::Array(a)) => a
                            .iter()
                            .filter_map(|x| {
                                x.as_str().map(|s| s.to_string()).or_else(|| {
                                    x["name"].as_str().map(|s| s.to_string())
                                })
                            })
                            .collect::<Vec<_>>()
                            .join(", "),
                        Some(other) => other["name"].as_str().unwrap_or("").to_string(),
                        None => String::new(),
                    }
                    .trim()
                    .to_string();
                    let dur = m
                        .get("duration")
                        .and_then(|d| d.as_str())
                        .map(iso_duration)
                        .unwrap_or(0);
                    if !title.is_empty() && !out.iter().any(|t| t.title == title) {
                        out.push(WebTrack {
                            title,
                            artist,
                            album: String::new(),
                            duration: dur,
                            service,
                            page: page.to_string(),
                            free_url: None,
                            preview: None,
                            art: None,
                            found: None,
                        video: false,
                        });
                    }
                                }
            }
            for val in m.values() {
                collect_recordings(val, service, page, out);
            }
        }
        Value::Array(a) => {
            for val in a {
                collect_recordings(val, service, page, out);
            }
        }
        _ => {}
    }
}

fn soundcloud_import(url: &str) -> Result<(String, Vec<WebTrack>), String> {
    let html = get_text(url).map_err(|_| "SoundCloud didn't answer. Check the link and your internet connection.".to_string())?;
    let mut tracks = Vec::new();
    let mut name = String::new();
    for chunk in html.split("<script") {
        let Some(end) = chunk.find("</script>") else { continue };
        if !chunk[..end].contains("ld+json") {
            continue;
        }
        let Some(v) = json_after(&chunk[..end], "") else { continue };
        let mut recs = Vec::new();
        collect_recordings(&v, "soundcloud", url, &mut recs);
        if recs.len() > tracks.len() {
            tracks = recs;
        }
        if let Some(Value::String(n)) = v.get("name") {
            name = n.clone();
        }
    }
    if tracks.is_empty() {
        let raw = meta_content(&html, "og:title").unwrap_or_default();
        let (title, artist) = split_og_by(&clean_og(&raw));
        if title.is_empty() {
            // Some SoundCloud pages answer a shell with no title in it, so the
            // words in the link are tried last.
            return url_words_import(url, "soundcloud", None);
        }
        tracks.push(WebTrack::blank(title, artist, "soundcloud", url.to_string()));
        tracks[0].art = meta_content(&html, "og:image");
    }
    if name.is_empty() {
        name = tracks.first().map(|t| t.title.clone()).unwrap_or_default();
    }
    Ok((name, capped(tracks)))
}

// -- services that only expose a page title (single track, matched by name)

fn clean_og(raw: &str) -> String {
    let mut s = raw.replace('\u{a0}', " ").trim().to_string();
    for mark in [
        " | TIDAL", " | Amazon Music", " | Qobuz", " | Pandora", " | iHeartRadio",
        " | Audiomack", " | Bandcamp", " - TIDAL", " on Pandora", " | iHeart",
        " on Apple Music", " on Apple", ": Listen on Audiomack", " - Listen on",
        " on Spotify", " on Deezer", " on SoundCloud", " on YouTube Music",
    ] {
        if let Some(i) = s.find(mark) {
            s.truncate(i);
        }
    }
    s.trim().to_string()
}

const SERVICE_NAMES: [&str; 10] = [
    "amazon music",
    "qobuz",
    "tidal",
    "spotify",
    "deezer",
    "pandora",
    "audiomack",
    "soundcloud",
    "bandcamp",
    "youtube music",
];

fn is_bare_service_name(text: &str) -> bool {
    let t = text.trim().to_ascii_lowercase();
    t.is_empty() || SERVICE_NAMES.contains(&t.as_str())
}

/// Song pages name a song either "Title by Artist" or "Artist - Title". Both
/// shapes are split so the artist isn't lost inside the title.
fn split_og_by(raw: &str) -> (String, String) {
    if let Some((a, t)) = raw.split_once(" - ") {
        let (a, t) = (a.trim(), t.trim());
        if !a.is_empty() && !t.is_empty() && a.split_whitespace().count() <= 5 {
            return (t.to_string(), a.to_string());
        }
    }
    split_by_artist(raw)
}

fn split_by_artist(raw: &str) -> (String, String) {
    if let Some(i) = raw.rfind(" by ") {
        let (title, artist) = (&raw[..i], &raw[i + 4..]);
        if !title.trim().is_empty() && !artist.trim().is_empty() {
            return (title.trim().to_string(), artist.trim().to_string());
        }
    }
    (raw.trim().to_string(), String::new())
}

fn og_single(url: &str, service: &'static str) -> Result<(String, Vec<WebTrack>), String> {
    // Plenty of service pages answer a bot with 403, or send a shell page with
    // no title in it. The words in the link are a second way in: they name the
    // song, and an open catalogue turns them into the real title and artist.
    let html = match get_text(url) {
        Ok(h) => h,
        Err(e) => return url_words_import(url, service, Some(&e)),
    };
    let raw = meta_content(&html, "og:title")
        .filter(|t| !is_bare_service_name(t))
        .or_else(|| meta_content(&html, "twitter:title").filter(|t| !is_bare_service_name(t)))
        .or_else(|| html_title(&html))
        .unwrap_or_default();
    let (title, artist) = split_og_by(&clean_og(&raw));
    if title.is_empty() {
        return url_words_import(url, service, None);
    }
    let name = title.clone();
    let mut track = WebTrack::blank(title, artist, service, url.to_string());
    track.art = meta_content(&html, "og:image").or_else(|| meta_content(&html, "twitter:image"));
    Ok((name, vec![track]))
}

fn html_title(html: &str) -> Option<String> {
    let start = html.find("<title")?;
    let open = html[start..].find('>')? + start + 1;
    let close = html[open..].find("</title")? + open;
    let text = decode_entities(html[open..close].trim());
    (!text.is_empty() && !is_bare_service_name(&text)).then_some(text)
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let end = tail.find(';').filter(|e| *e <= 8);
        match end {
            Some(e) => {
                let code = &tail[1..e];
                let ch = match code {
                    "amp" => Some('&'),
                    "quot" => Some('"'),
                    "apos" | "#39" => Some('\''),
                    "nbsp" => Some(' '),
                    "ndash" => Some('-'),
                    "mdash" => Some('-'),
                    other => other
                        .strip_prefix("#x")
                        .or_else(|| other.strip_prefix("#X"))
                        .and_then(|h| u32::from_str_radix(h, 16).ok())
                        .or_else(|| other.strip_prefix('#').and_then(|d| d.parse().ok()))
                        .and_then(char::from_u32),
                };
                match ch {
                    Some(c) => out.push(c),
                    None => out.push_str(&tail[..=e]),
                }
                rest = &tail[e + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The readable words in a link, e.g. `/us-en/album/hotel-california-eagles/
/// 0075993125240` gives "hotel california eagles". Ids and language segments
/// are dropped. These words are searched in an open catalogue, so a page that
/// refuses to be read still ends in the right song.
fn url_words(url: &str) -> String {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let path = rest.split(['?', '#']).next().unwrap_or("");
    let mut words: Vec<String> = Vec::new();
    for seg in path.split('/').skip(1) {
        let seg = seg.trim();
        if seg.is_empty() || seg.contains('.') {
            continue;
        }
        let asin = seg.len() == 10
            && seg.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            && seg.chars().any(|c| c.is_ascii_digit());
        let looks_like_id = seg.chars().all(|c| c.is_ascii_digit())
            || asin
            || (seg.len() >= 12 && !seg.contains('-'))
            || seg.split_once('-').is_some_and(|(_, b)| b.len() >= 12 && b.chars().all(|c| c.is_ascii_alphanumeric()) && !b.contains('-'));
        if looks_like_id {
            continue;
        }
        // "us-en", "gb-en" and friends say where, not what.
        let lang = seg.len() == 5 && seg.as_bytes()[2] == b'-' && seg[3..].len() == 2;
        const FILLER: [&str; 8] = [
            "album", "track", "tracks", "song", "songs", "browse", "playlist", "intl",
        ];
        if lang || FILLER.contains(&seg) {
            continue;
        }
        for w in seg.split('-') {
            if !w.is_empty() {
                words.push(w.to_string());
            }
        }
    }
    words.join(" ")
}

fn service_label(service: &str) -> &'static str {
    match service {
        "spotify" => "Spotify",
        "apple" => "Apple Music",
        "youtube" => "YouTube",
        "deezer" => "Deezer",
        "tidal" => "TIDAL",
        "amazon" => "Amazon Music",
        "qobuz" => "Qobuz",
        "pandora" => "Pandora",
        "iheart" => "iHeartRadio",
        "audiomack" => "Audiomack",
        "soundcloud" => "SoundCloud",
        "bandcamp" => "Bandcamp",
        _ => "The service",
    }
}

/// Second way in when the page itself can't be read: the words in the link are
/// looked up in an open catalogue. A song link names one song, so the closest
/// catalogue hit is taken.
fn url_words_import(
    url: &str,
    service: &'static str,
    page_error: Option<&str>,
) -> Result<(String, Vec<WebTrack>), String> {
    let words = url_words(url);
    let label = service_label(service);
    let tip = format!(
        "The {label} page couldn't be read. Paste the link from the song's own page, or type \"Artist - Title\" in the box instead."
    );
    if words.is_empty() {
        return Err(match page_error {
            Some(e) => format!("{tip} ({e})"),
            None => tip,
        });
    }
    let found = itunes_lookup(&words, &words).ok_or_else(|| match page_error {
        Some(e) => format!("{tip} ({e})"),
        None => tip.clone(),
    })?;
    let title = found["trackName"].as_str().unwrap_or("").trim().to_string();
    if title.is_empty() {
        return Err(tip);
    }
    let mut t = WebTrack::blank(
        title.clone(),
        found["artistName"].as_str().unwrap_or("").trim().to_string(),
        service,
        url.to_string(),
    );
    t.album = found["collectionName"].as_str().unwrap_or("").to_string();
    t.duration = found["trackTimeMillis"].as_u64().unwrap_or(0) / 1000;
    t.art = found["artworkUrl100"]
        .as_str()
        .map(|u| u.replace("100x100bb", "1000x1000bb"));
    t.preview = found["previewUrl"].as_str().map(|s| s.to_string());
    Ok((t.title.clone(), vec![t]))
}

// ---------------------------------------------------------------- download

/// The bundled engines as they are called on this system: Windows adds `.exe`,
/// a Mac does not.
const YTDLP_NAME: &str = if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" };
const DENO_NAME: &str = if cfg!(windows) { "deno.exe" } else { "deno" };

/// The bundled yt-dlp engine, which keeps working with YouTube's current
/// streaming system and is also used to find full copies of songs that
/// other services only offer as short previews.
fn ytdlp_path() -> Option<PathBuf> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(YTDLP_NAME);
    if path.is_file() {
        return Some(path);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(near) = exe.parent().map(|d| d.join(YTDLP_NAME)) {
            if near.is_file() {
                return Some(near);
            }
        }
    }
    on_path(YTDLP_NAME)
}

/// The bundled JavaScript engine. YouTube now encrypts its stream addresses
/// behind a script challenge; without a runtime to solve it the download
/// engine gets 403 answers or finds only still images, which is why some
/// songs used to fail.
fn deno_path() -> Option<PathBuf> {
    let mut bases = vec![PathBuf::from(env!("CARGO_MANIFEST_DIR"))];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            bases.push(dir.to_path_buf());
        }
    }
    bases
        .into_iter()
        .map(|d| d.join(DENO_NAME))
        .find(|p| p.is_file())
        .or_else(|| on_path(DENO_NAME))
}


/// Downloads the full audio for a page or a `ytsearch1:` query with yt-dlp.
/// Several client settings are tried in turn, because YouTube's block of the
/// moment changes which ones work. Returns the downloaded file; the caller
/// converts and tags it.
fn ytdlp_download(
    url: &str,
    dir: &Path,
    video: bool,
    progress: &dyn Fn(&str),
) -> Result<PathBuf, String> {
    let js = deno_path();
    let rounds: [&[&str]; 3] = [
        &[],
        &["--extractor-args", "youtube:player_client=tv_embedded,web_safari,default"],
        &["--extractor-args", "youtube:player_client=tv_embedded,tv,ios,mweb"],
    ];
    let mut last = String::new();
    for (n, extra) in rounds.iter().enumerate() {
        if n > 0 {
            progress("Searching another copy\u{2026}");
        }
        match ytdlp_attempt(url, dir, video, progress, extra, js.as_deref()) {
            Ok(p) => return Ok(p),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn ytdlp_attempt(
    url: &str,
    dir: &Path,
    video: bool,
    progress: &dyn Fn(&str),
    extra: &[&str],
    js: Option<&Path>,
) -> Result<PathBuf, String> {
    use std::process::Stdio;
    let exe = ytdlp_path().ok_or(
        "The download engine (yt-dlp.exe) is missing from the Soundloop folder. Reinstall Soundloop to restore downloads.",
    )?;
    let _ = fs::remove_dir_all(dir);
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let out = dir.join("audio.%(ext)s");
    let mut cmd = std::process::Command::new(&exe);
    cmd.cfg_quiet();
    cmd.args([
        "--no-playlist",
        "--no-warnings",
        "--newline",
        "--no-part",
        "--force-overwrites",
        "--retries",
        "2",
        "--fragment-retries",
        "2",
        "--concurrent-fragments",
        "4",
        "--socket-timeout",
        "20",
    ]);
    if video {
        // Picture and sound together: MP4 up to 1080p, then whatever plays.
        cmd.args([
            "-f",
            "bestvideo[ext=mp4][height<=1080]+bestaudio[ext=m4a]/bestvideo[height<=1080]+bestaudio/best",
            "--merge-output-format",
            "mp4",
        ]);
    } else {
        cmd.args(["-f", "bestaudio[ext=m4a]/bestaudio/best"]);
    }
    if let Some(js) = js {
        cmd.arg("--js-runtimes")
            .arg(format!("deno:{}", js.display()));
    }
    cmd.args(extra)
        .arg("--ffmpeg-location")
        .arg(super::ffmpeg_path())
        .arg("-o")
        .arg(&out)
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    if let Some(err) = child.stderr.take() {
        std::thread::spawn(move || {
            use std::io::BufRead as _;
            for line in std::io::BufReader::new(err).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(240);
    let mut text = String::new();
    let success;
    loop {
        while let Ok(line) = rx.try_recv() {
            read_progress(&line, progress);
            text.push_str(&line);
            text.push('\n');
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                success = status.success();
                break;
            }
            Ok(None) => {}
            Err(e) => return Err(e.to_string()),
        }
        if std::time::Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("The download took too long and was stopped.".into());
        }
        std::thread::sleep(Duration::from_millis(70));
    }
    while let Ok(line) = rx.try_recv() {
        text.push_str(&line);
        text.push('\n');
    }
    if !success {
        let tail: String = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with("[download]") && !l.starts_with("[youtube"))
            .rev()
            .take(2)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" ");
        return Err(if tail.is_empty() {
            "The source refused the request.".to_string()
        } else {
            format!("The source refused the request ({tail}).")
        });
    }
    let mut found = None;
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("audio.") && super::is_audio(Path::new(&name)) {
                found = Some(e.path());
            }
        }
    }
    let file = found.ok_or("The download produced no audio file; try again.")?;
    if fs::metadata(&file).map(|m| m.len()).unwrap_or(0) < 512 {
        return Err("The download came back empty; the source refused the request. Try again or pick another song.".into());
    }
    Ok(file)
}

/// Reads a `[download] 42.1%` line into friendly progress text.
fn read_progress(line: &str, progress: &dyn Fn(&str)) {
    let Some(rest) = line.split("[download]").nth(1) else {
        return;
    };
    let Some(pct) = rest.split('%').next() else {
        return;
    };
    if let Some(n) = pct.trim().rsplit(' ').next().and_then(|s| s.parse::<u32>().ok()) {
        if n <= 100 {
            progress(&format!("Downloading {n}%"));
        }
    }
}


/// One place a song can be fetched from, best copy first.
enum Source {
    /// A direct unprotected stream from the service itself.
    Stream(String, &'static str),
    /// A full copy already found by the locator.
    Located(Found),
    /// The track's own page, downloaded with the bundled engine.
    Page(String),
    /// Look the song up in the open catalogues, then fetch the copy found.
    Locate,
    /// A search for the song on YouTube, full copy.
    Search(String),
    /// A short official preview, used when nothing else answers.
    Preview(String),
}

/// Every way this song could be saved, so one bad source no longer means
/// "Failed". Previews come last because they are only 30 seconds.
fn candidates(t: &WebTrack) -> Vec<Source> {
    let mut list = Vec::new();
    if let Some((u, ext)) = &t.free_url {
        list.push(Source::Stream(u.clone(), ext));
    }
    if let Some(f) = &t.found {
        list.push(Source::Located(f.clone()));
    }
    if t.service == "youtube" {
        list.push(Source::Page(t.page.clone()));
    }
    // The locator comes before the loose searches: it names the song exactly
    // through the open catalogues, so covers and karaoke copies lose.
    list.push(Source::Locate);
    let query = track_query(t);
    list.push(Source::Search(query.clone()));
    if !t.artist.is_empty() {
        let title = clean_title(t);
        let alt = if norm(&title).contains(&norm(&t.artist)) {
            format!("{title} audio")
        } else {
            format!("{} {} audio", t.artist, title)
        };
        if alt != query {
            list.push(Source::Search(alt));
        }
    }
    if let Some(p) = &t.preview {
        list.push(Source::Preview(p.clone()));
    }
    list
}

/// A unique, readable temp name so two songs never share a working file.
fn temp_stem(t: &WebTrack) -> String {
    let mut hash: u64 = 1469598103934665603;
    for b in t.page.bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    format!("{}-{:06x}", sanitize(&track_query(t)), hash & 0xff_ffff)
}

/// Resolves, downloads and converts one web track. Runs on a worker thread.
/// Sources are tried in order and a conversion that fails on one file is
/// retried from the next source. The saved file is tagged with its title,
/// artist and album, and the cover art is embedded when the service (or
/// Apple's public catalogue) shows one.
pub fn fetch_and_convert(
    t: &WebTrack,
    dir: &Path,
    f: usize,
    q: &str,
    progress: &dyn Fn(&str),
) -> Result<Saved, String> {
    let tmp = std::env::temp_dir().join("soundloom-web");
    fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let stem = temp_stem(t);
    let keys = super::drm::load_keys();
    let mut failures: Vec<String> = Vec::new();
    // Set when the locator names the song exactly, so the saved file also
    // carries the catalogue's spelling, album and cover.
    let mut located: Option<WebTrack> = None;
    for (i, source) in candidates(t).into_iter().enumerate() {
        if i > 0 {
            progress("Trying another copy\u{2026}");
        }
        let preview = matches!(source, Source::Preview(_));
        let (raw, expected) = match fetch_raw(t, &source, &mut located, &tmp, &stem, progress) {
            Ok(raw) => raw,
            Err(e) => {
                failures.push(e);
                continue;
            }
        };
        if fs::metadata(&raw).map(|m| m.len()).unwrap_or(0) < 512 {
            let _ = fs::remove_file(&raw);
            failures.push("The download came back empty.".to_string());
            continue;
        }
        // A protected copy is unlocked with a saved key before it is used.
        let raw = match super::drm::prepare(&raw, &keys) {
            Ok(clear) => clear,
            Err(e) => {
                let _ = fs::remove_file(&raw);
                failures.push(e);
                continue;
            }
        };
        if expected > 0 {
            if let Some(secs) = audio_seconds(&raw) {
                if secs.abs_diff(expected) > 25 {
                    let _ = fs::remove_file(&raw);
                    failures.push(format!(
                        "The copy was {}:{:02} long instead of {}:{:02}.",
                        secs / 60,
                        secs % 60,
                        expected / 60,
                        expected % 60
                    ));
                    continue;
                }
            }
        }
        let tag_track = located.as_ref().unwrap_or(t);
        match save(tag_track, &raw, &tmp, &stem, dir, f, q, progress) {
            Ok(path) => {
                let _ = fs::remove_file(&raw);
                return Ok(Saved {
                    path,
                    preview,
                });
            }
            Err(e) => {
                let _ = fs::remove_file(&raw);
                failures.push(e);
            }
        }
    }
    let last = failures
        .last()
        .cloned()
        .unwrap_or_else(|| "no source answered".to_string());
    Err(format!(
        "Couldn't save this song. {last} It can be retried later."
    ))
}

/// Fetches one source. Returns the file and, for copies an exact song length
/// is known for, how long the copy should be.
fn fetch_raw(
    t: &WebTrack,
    source: &Source,
    located: &mut Option<WebTrack>,
    tmp: &Path,
    stem: &str,
    progress: &dyn Fn(&str),
) -> Result<(PathBuf, u64), String> {
    match source {
        Source::Stream(u, ext) => {
            let raw = tmp.join(format!("{stem}.{ext}"));
            progress("Downloading\u{2026}");
            download(u, &raw, progress)?;
            Ok((raw, 0))
        }
        Source::Located(f) => {
            progress("Downloading the located copy\u{2026}");
            let raw = ytdlp_download(&f.url, &tmp.join("ytdl-run"), t.video, progress)?;
            Ok((raw, f.duration))
        }
        Source::Page(page) => {
            progress("Downloading\u{2026}");
            let raw = ytdlp_download(page, &tmp.join("ytdl-run"), t.video, progress)?;
            Ok((raw, 0))
        }
        Source::Locate => {
            progress("Locating the song\u{2026}");
            let (lt, f) = locate(t)?;
            let expected = lt.duration;
            *located = Some(lt);
            progress("Downloading\u{2026}");
            let raw = ytdlp_download(&f.url, &tmp.join("ytdl-run"), t.video, progress)?;
            Ok((raw, expected))
        }
        Source::Search(query) => {
            progress("Finding a full copy\u{2026}");
            let raw = ytdlp_download(&format!("ytsearch1:{query}"), &tmp.join("ytdl-run"), t.video, progress)?;
            Ok((raw, 0))
        }
        Source::Preview(p) => {
            let raw = tmp.join(format!("{stem}-preview.mp3"));
            progress("Saving a short preview\u{2026}");
            download(p, &raw, progress)?;
            Ok((raw, 0))
        }
    }
}

/// The audio file's length in seconds, read from ffmpeg's header line.
pub fn audio_seconds(path: &Path) -> Option<u64> {
    let out = std::process::Command::new(super::ffmpeg_path())
        .cfg_quiet()
        .args(["-hide_banner", "-i"])
        .arg(path)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stderr);
    let at = text.find("Duration: ")? + "Duration: ".len();
    let stamp: String = text.chars().skip(at).take(11).collect();
    let mut parts = stamp.split(':');
    let h = parts.next()?.trim().parse::<u64>().ok()?;
    let m = parts.next()?.parse::<u64>().ok()?;
    let s = parts.next()?.split('.').next()?.parse::<u64>().ok()?;
    Some(h * 3600 + m * 60 + s)
}

/// Adds the song information and cover art, then converts.
#[allow(clippy::too_many_arguments)]
fn save(
    t: &WebTrack,
    raw: &Path,
    tmp: &Path,
    stem: &str,
    dir: &Path,
    f: usize,
    q: &str,
    progress: &dyn Fn(&str),
) -> Result<PathBuf, String> {
    progress("Adding song info\u{2026}");
    let itunes = if t.art.is_none() || t.album.is_empty() {
        itunes_lookup(&t.title, &track_query(t))
    } else {
        None
    };
    let mut album = t.album.clone();
    if album.is_empty() {
        if let Some(v) = &itunes {
            let hit = v["trackName"]
                .as_str()
                .map(|s| norm(s) == song_key(t))
                .unwrap_or(false);
            if hit {
                album = v["collectionName"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
            }
        }
    }
    if t.video {
        return keep_video(t, raw, dir, stem, progress);
    }
    let mut cover_path = None;
    let mut cover_kind = None;
    if let Some(url) = cover_url(t, itunes.as_ref()) {
        if let Ok(bytes) = get(&url, &[]) {
            if let Some(kind) = image_kind(&bytes).filter(|_| bytes.len() >= 1024) {
                let cp = tmp.join(format!("{stem}.cover"));
                if fs::write(&cp, &bytes).is_ok() {
                    cover_path = Some(cp);
                    cover_kind = Some(kind);
                }
            }
        }
    }
    progress("Converting\u{2026}");
    // The rest of the song information, in the spelling players sort and
    // browse by. Album artist and track number come from the catalogue when
    // the song has a matching one.
    let (mut album_artist, mut track, mut year, mut genre) =
        (String::new(), String::new(), String::new(), String::new());
    if let Some(v) = &itunes {
        if v["trackName"].as_str().map(|s| norm(s) == song_key(t)).unwrap_or(false) {
            for (field, slot) in [
                ("artistName", &mut album_artist),
                ("trackNumber", &mut track),
                ("releaseDate", &mut year),
                ("primaryGenreName", &mut genre),
            ] {
                if let Some(text) = v[field].as_str() {
                    *slot = text.to_string();
                } else if let Some(num) = v[field].as_u64() {
                    *slot = num.to_string();
                }
            }
            // "1999-05-17T07:00:00Z" keeps only its year.
            year.truncate(year.find('T').unwrap_or(year.len()).min(10));
            if let Some(count) = v["trackCount"].as_u64() {
                if !track.is_empty() {
                    track = format!("{track}/{count}");
                }
            }
        }
    }
    if album_artist.is_empty() {
        album_artist = t.artist.clone();
    }
    let meta = super::Meta {
        title: t.title.clone(),
        artist: t.artist.clone(),
        album,
        album_artist,
        track,
        year,
        genre,
        cover: cover_path.clone(),
        cover_kind,
    };
    let secs = (t.duration > 0)
        .then_some(t.duration)
        .or_else(|| audio_seconds(raw));
    let out = super::convert_progress(
        raw.to_path_buf(),
        dir.to_path_buf(),
        f,
        q,
        Some(&meta),
        secs,
        &|p| progress(&format!("Converting {:.0}%", (p * 100.0).round())),
    );
    if let Some(cp) = cover_path {
        let _ = fs::remove_file(cp);
    }
    out.map_err(short_ffmpeg_error)
}

/// Copies a downloaded video into the output folder under the song's name.
/// Nothing is re-encoded: the picture and sound are kept exactly as they came.
fn keep_video(
    t: &WebTrack,
    raw: &Path,
    dir: &Path,
    stem: &str,
    progress: &dyn Fn(&str),
) -> Result<PathBuf, String> {
    progress("Saving the video\u{2026}");
    let ext = raw
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .filter(|e| matches!(e.as_str(), "mp4" | "webm" | "mkv" | "mov" | "m4a" | "mp3"))
        .unwrap_or_else(|| "mp4".into());
    let mut dst = dir.join(format!("{stem}.{ext}"));
    let mut i = 1;
    while dst.exists() {
        dst = dir.join(format!("{stem} ({i}).{ext}"));
        i += 1;
    }
    fs::copy(raw, &dst).map_err(|e| format!("The video couldn't be saved ({e})."))?;
    let _ = &t.title;
    progress("Done");
    Ok(dst)
}

/// `keep_video` for a test, which needs no download.
#[cfg(test)]
pub fn keep_video_for_test(
    t: &WebTrack,
    raw: &std::path::Path,
    dir: &std::path::Path,
    stem: &str,
) -> Result<std::path::PathBuf, String> {
    keep_video(t, raw, dir, stem, &|_| {})
}

/// The whole save path (cover fetched, fields written, file converted) for a
/// test, saving an MP3 into `dir`. The song's own preview is the source.
#[cfg(test)]
fn save_for_test(t: &WebTrack, dir: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let url = t.preview.as_ref().ok_or("no preview to convert")?;
    let tmp = dir.to_path_buf();
    let raw = tmp.join("source.part");
    download(url, &raw, &|_| {})?;
    let stem = format!("{}-{}", t.artist, t.title);
    save(t, &raw, &tmp, &sanitize(&stem), dir, 0, "192k", &|_| {})
}

/// ffmpeg's first line is the useful one; the rest is noise.
fn short_ffmpeg_error(text: String) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("the audio couldn't be converted");
    let line = line.strip_prefix("ffmpeg: ").unwrap_or(line);
    if line.len() > 160 {
        format!("{}�?�", line.chars().take(160).collect::<String>())
    } else {
        line.to_string()
    }
}


fn download(url: &str, dest: &Path, progress: &dyn Fn(&str)) -> Result<(), String> {
    let resp = agent()
        .get(url)
        .set("User-Agent", UA)
        .timeout(Duration::from_secs(600))
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(403 | 401, _) => {
                "The service turned the download away (the link may have expired).".to_string()
            }
            ureq::Error::Status(404, _) => "That track is no longer on the service.".to_string(),
            ureq::Error::Status(c, _) => format!("The audio server answered with error {c}."),
            _ => format!("The audio server couldn't be reached: {e}"),
        })?;
    let total = resp
        .header("Content-Length")
        .and_then(|v| v.parse::<u64>().ok());
    let mut reader = resp.into_reader();
    let part = dest.with_extension("part");
    let mut file = fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut buf = [0u8; 16384];
    let mut got = 0u64;
    let mut last = 0u64;
    loop {
        let n = match reader.read(&mut buf) {
            Ok(n) => n,
            Err(e) => {
                let _ = fs::remove_file(&part);
                return Err(format!("The download was interrupted: {e}"));
            }
        };
        if n == 0 {
            break;
        }
        if let Err(e) = file.write_all(&buf[..n]) {
            let _ = fs::remove_file(&part);
            return Err(e.to_string());
        }
        got += n as u64;
        if let Some(total) = total {
            let pct = got * 100 / total.max(1);
            if pct >= last + 5 && pct <= 100 {
                last = pct;
                progress(&format!("Downloading {pct}%"));
            }
        }
    }
    drop(file);
    fs::rename(&part, dest).map_err(|e| {
        let _ = fs::remove_file(&part);
        e.to_string()
    })?;
    Ok(())
}

/// The best cover-art URL for a track: the service's own, else Apple's catalogue.
fn cover_url(t: &WebTrack, itunes: Option<&Value>) -> Option<String> {
    let raw = match &t.art {
        Some(a) => a.clone(),
        None => itunes.and_then(|v| v["artworkUrl100"].as_str())?.to_string(),
    };
    let full = if raw.starts_with("//") {
        format!("https:{raw}")
    } else {
        raw
    };
    Some(bigger_cover(&full))
}

/// A bigger copy of a thumbnail, so the art is sharp at player and library
/// size. Sizes are only rewritten where the shape of the address is known.
fn bigger_cover(url: &str) -> String {
    for (from, to) in [
        ("100x100bb", "1000x1000bb"),
        ("/100x100/", "/600x600/"),
        ("100x100-", "600x600-"),
        ("=s100-", "=s600-"),
        ("/100/", "/600/"),
    ] {
        if url.contains(from) {
            return url.replace(from, to);
        }
    }
    url.to_string()
}

/// What kind of picture these bytes are, if any. Services hand out WebP and
/// AVIF as well as JPEG and PNG, and the tag writer must be told which.
fn image_kind(b: &[u8]) -> Option<ImageKind> {
    if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(ImageKind::Jpeg);
    }
    if b.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        return Some(ImageKind::Png);
    }
    // "RIFF....WEBP"
    if b.len() >= 12 && b.starts_with(b"RIFF") && &b[8..12] == b"WEBP" {
        return Some(ImageKind::Webp);
    }
    // ISO media file with an "ftyp" box: AVIF/HEIC and friends.
    if b.len() >= 12 && &b[4..8] == b"ftyp" {
        return Some(ImageKind::Other);
    }
    None
}

// ---------------------------------------------------------------- transfer

/// Services whose public search can be used to re-find songs. (id, label)
pub const TRANSFER_TARGETS: [(&str, &str); 3] = [
    ("youtube", "YouTube"),
    ("apple", "Apple Music"),
    ("deezer", "Deezer"),
];

/// Lower-cased ASCII letters and digits only, for comparing song titles
/// (accents are folded so "Café" matches "Cafe").
fn norm(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(deaccent)
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn deaccent(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'æ' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ð' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ý' | 'ÿ' => 'y',
        'š' => 's',
        'ž' => 'z',
        other => other,
    }
}

/// A search link on the target service, shown for songs that could not be
/// re-found there, so none of them drop out of a transfer unseen.
fn search_link(target: &str, t: &WebTrack) -> Option<String> {
    let q = urlencode(&track_query(t));
    let base = match target {
        "youtube" => "https://www.youtube.com/results?search_query=",
        "apple" => "https://music.apple.com/search?term=",
        "deezer" => "https://www.deezer.com/search/",
        _ => return None,
    };
    Some(format!("{base}{q}"))
}

fn csv_field(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// Drops the tracking parameter Apple appends to catalogue links.
fn clean_itunes_url(u: &str) -> String {
    u.split("&uo=").next().unwrap_or(u).to_string()
}

/// Apple's public iTunes search - no sign-in needed.
fn itunes_lookup(title: &str, query: &str) -> Option<Value> {
    let text = get_text(&format!(
        "https://itunes.apple.com/search?term={}&entity=song&limit=5",
        urlencode(query)
    ))
    .ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let results = v["results"].as_array()?;
    let want = norm(title);
    results
        .iter()
        .find(|r| norm(r["trackName"].as_str().unwrap_or("")) == want)
        .or_else(|| results.first())
        .cloned()
}

/// The comparable song key: cleaned title with a leading artist removed,
/// so "Adele - Hello" and "Hello" by Adele compare equal.
fn song_key(t: &WebTrack) -> String {
    let mut key = norm(&clean_title(t));
    if !t.artist.is_empty() {
        let artist = norm(&t.artist);
        if key.starts_with(&artist) {
            key = key[artist.len()..].to_string();
        }
    }
    key
}

/// Messages from the "locate all songs" worker thread.
pub enum LocateMsg {
    Phase(usize, String),
    Done(usize, Result<(WebTrack, Found), String>),
}

// ---------------------------------------------------------------- locate

/// Words that belong to the packaging of an upload rather than the song.
const PACKAGING: [&str; 9] = [
    "the", "and", "official", "audio", "video", "lyrics", "feat", "remaster", "remastered",
];

/// Words that mark a copy that is not the song itself.
const NOT_THE_SONG: [&str; 8] = [
    "karaoke", "cover", "instrumental", "reaction", "tutorial", "slowed", "8d", "nightcore",
];

fn norm_words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .chars()
        .map(deaccent)
        .map(|c| if c.is_ascii_alphanumeric() || c == '\'' { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .map(|w| w.trim_matches('\'').to_string())
        .filter(|w| w.len() > 1 && !PACKAGING.contains(&w.as_str()))
        .collect()
}

/// A catalogue entry for a song, gathered from an open catalogue search.
struct SongFact {
    title: String,
    artist: String,
    album: String,
    art: Option<String>,
    duration: u64,
    via: &'static str,
}

/// Asks both open catalogues what they know about this song. They are the
/// directories that can name a song exactly, including ones whose title the
/// service wrote loosely ("feat." credits, remasters, live versions).
fn catalogue_facts(t: &WebTrack) -> Vec<SongFact> {
    let query = track_query(t);
    let mut out = Vec::new();
    if let Ok(text) = get_text(&format!(
        "https://itunes.apple.com/search?term={}&entity=song&limit=5",
        urlencode(&query)
    )) {
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            for r in v["results"].as_array().into_iter().flatten() {
                out.push(SongFact {
                    title: r["trackName"].as_str().unwrap_or("").to_string(),
                    artist: r["artistName"].as_str().unwrap_or("").to_string(),
                    album: r["collectionName"].as_str().unwrap_or("").to_string(),
                    art: r["artworkUrl100"]
                        .as_str()
                        .map(|u| u.replace("100x100bb", "600x600bb")),
                    duration: r["trackTimeMillis"].as_u64().unwrap_or(0) / 1000,
                    via: "the Apple catalogue",
                });
            }
        }
    }
    if let Ok(text) = get_text(&format!(
        "https://api.deezer.com/search?q={}&limit=5",
        urlencode(&query)
    )) {
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            for r in v["data"].as_array().into_iter().flatten() {
                let art = r["album"]["cover_xl"]
                    .as_str()
                    .or_else(|| r["album"]["cover_big"].as_str())
                    .map(str::to_string);
                out.push(SongFact {
                    title: r["title"].as_str().unwrap_or("").to_string(),
                    artist: r["artist"]["name"].as_str().unwrap_or("").to_string(),
                    album: r["album"]["title"].as_str().unwrap_or("").to_string(),
                    art,
                    duration: r["duration"].as_u64().unwrap_or(0),
                    via: "the Deezer catalogue",
                });
            }
        }
    }
    out
}

/// How well a catalogue entry matches the wanted song. A different title or
/// artist loses points, and a wildly different length loses more.
fn fact_score(t: &WebTrack, f: &SongFact) -> i32 {
    let want = song_key(t);
    let got = norm(&f.title);
    if want.is_empty() || got.is_empty() {
        return 0;
    }
    let mut score = if got == want {
        60
    } else if got.contains(&want) || want.contains(&got) {
        42
    } else {
        let words = norm_words(&clean_title(t));
        let hits = words.iter().filter(|w| got.contains(w.as_str())).count();
        if words.is_empty() || hits * 10 < words.len() * 6 {
            return 0;
        }
        28 + hits as i32 * 2
    };
    if !t.artist.is_empty() {
        let a = norm(&t.artist);
        let g = norm(&f.artist);
        if a == g {
            score += 30;
        } else if !g.is_empty() && (g.contains(&a) || a.contains(&g)) {
            score += 16;
        } else {
            score -= 14;
        }
    }
    if t.duration > 0 && f.duration > 0 {
        let d = t.duration.abs_diff(f.duration);
        if d <= 5 {
            score += 12;
        } else if d <= 20 {
            score += 6;
        } else if d > 45 {
            score -= 18;
        }
    }
    score
}

/// How well an upload's title fits the song, so a karaoke or a slowed copy
/// is passed over. Anything under 35 is treated as a different song.
fn upload_score(want: &str, artist: &str, got: &str) -> i32 {
    let got_n = norm(got);
    if got_n.is_empty() {
        return 0;
    }
    let want_key = norm(want);
    let words = norm_words(want);
    if want_key.is_empty() || words.is_empty() {
        return 0;
    }
    let hits = words.iter().filter(|w| got_n.contains(w.as_str())).count();
    if hits * 10 < words.len() * 6 {
        return 0;
    }
    let mut score = if got_n.contains(&want_key) {
        55
    } else {
        30 + hits as i32 * 2
    };
    if !artist.is_empty() {
        if got_n.contains(&norm(artist)) {
            score += 22;
        } else {
            score -= 8;
        }
    }
    for bad in NOT_THE_SONG {
        if got_n.contains(bad) && !want_key.contains(bad) {
            score -= 18;
        }
    }
    score
}

/// Runs the bundled engine briefly and returns what it printed.
fn engine_output(args: &[String], secs: u64) -> Result<String, String> {
    use std::process::Stdio;
    let exe = ytdlp_path().ok_or(
        "The download engine (yt-dlp.exe) is missing from the Soundloop folder. Reinstall Soundloop to restore downloads.",
    )?;
    let mut cmd = std::process::Command::new(exe);
    cmd.cfg_quiet();
    cmd.args(["--flat-playlist", "--no-warnings", "--playlist-items", "1-6"]);
    cmd.args(args);
    cmd.stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let deadline = std::time::Instant::now() + Duration::from_secs(secs);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {}
            Err(e) => return Err(e.to_string()),
        }
        if std::time::Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("The song search took too long.".into());
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    let mut text = String::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_string(&mut text);
    }
    Ok(text)
}

/// Searches the music catalogue of YouTube, which lists songs rather than
/// everything, and returns video id + upload title.
fn uploads(query: &str) -> Vec<(String, String)> {
    let url = format!("https://music.youtube.com/search?q={}", urlencode(query));
    let args = vec!["--print".to_string(), "%(id)s\t%(title)s".to_string(), url];
    let Ok(text) = engine_output(&args, 45) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| {
            let (id, title) = line.split_once('\t')?;
            let id = id.trim();
            let title = html_unescape(title);
            if id.len() != 11 || title.trim().is_empty() {
                return None;
            }
            Some((id.to_string(), title))
        })
        .collect()
}

/// Looks the song up in the open catalogues and then for a full upload of it.
/// The catalogue fixes loose titles, and its length is carried along so a
/// wrong copy can be spotted. Returns the track with the found copy attached.
pub fn locate(t: &WebTrack) -> Result<(WebTrack, Found), String> {
    if let Some(f) = &t.found {
        return Ok((t.clone(), f.clone()));
    }
    let facts = catalogue_facts(t);
    let mut best: Option<(i32, SongFact)> = None;
    for f in facts {
        let s = fact_score(t, &f);
        if s >= 40 && best.as_ref().map(|(b, _)| s > *b).unwrap_or(true) {
            best = Some((s, f));
        }
    }
    let Some((_, fact)) = best else {
        return Err("The open catalogues couldn't place this song.".into());
    };
    let mut located = t.clone();
    if !fact.title.trim().is_empty() {
        located.title = fact.title.trim().to_string();
    }
    if !fact.artist.trim().is_empty() {
        located.artist = fact.artist.trim().to_string();
    }
    if located.album.is_empty() {
        located.album = fact.album;
    }
    if located.art.is_none() {
        located.art = fact.art;
    }
    if located.duration == 0 {
        located.duration = fact.duration;
    }
    let mut found = Found {
        via: fact.via.to_string(),
        duration: fact.duration,
        ..Default::default()
    };
    for query in [
        format!("{} {}", located.artist, located.title),
        format!("{} {} audio", located.artist, located.title),
        format!("{} {} song", located.artist, located.title),
    ] {
        for (id, title) in uploads(&query) {
            if upload_score(&located.title, &located.artist, &title) >= 35 {
                found.url = format!("https://www.youtube.com/watch?v={id}");
                found.title = title;
                break;
            }
        }
        if !found.url.is_empty() {
            break;
        }
    }
    if found.url.is_empty() {
        return Err("A catalogue entry was found, but no full copy of the song turned up.".into());
    }
    located.found = Some(found.clone());
    Ok((located, found))
}


/// Finds a song on the target service. Returns (link, exact_title_match).
fn transfer_match(t: &WebTrack, target: &str) -> Result<(String, bool), String> {
    let query = track_query(t);
    let title_key = song_key(t);
    match target {
        "youtube" => {
            for q in [&query, &t.title] {
                if let Ok(id) = youtube_search_first(q) {
                    return Ok((format!("https://www.youtube.com/watch?v={id}"), true));
                }
            }
            Err("no video turned up in YouTube's search".into())
        }
        "apple" => {
            for q in [&query, &t.title] {
                let Some(v) = itunes_lookup(&t.title, q) else { continue };
                let Some(link) = v["trackViewUrl"].as_str() else { continue };
                let exact = v["trackName"]
                    .as_str()
                    .map(|s| norm(s) == title_key)
                    .unwrap_or(false);
                return Ok((clean_itunes_url(link), exact));
            }
            Err("no song turned up in Apple's catalogue search".into())
        }
        "deezer" => {
            for q in [&query, &t.title] {
                let text = get_text(&format!(
                    "https://api.deezer.com/search?q={}&limit=5",
                    urlencode(q)
                ))?;
                let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
                let Some(items) = v["data"].as_array() else { continue };
                if let Some(d) = items
                    .iter()
                    .find(|d| norm(d["title"].as_str().unwrap_or("")) == title_key)
                {
                    if let Some(id) = d["id"].as_u64() {
                        return Ok((format!("https://www.deezer.com/track/{id}"), true));
                    }
                }
                if let Some(id) = items.first().and_then(|d| d["id"].as_u64()) {
                    return Ok((format!("https://www.deezer.com/track/{id}"), false));
                }
            }
            Err("no song turned up in Deezer's search".into())
        }
        other => Err(format!("unknown transfer target \u{201c}{other}\u{201d}")),
    }
}

/// Messages from the transfer worker thread.
pub enum TransferMsg {
    Status(String),
    Done(Result<(String, PathBuf), String>),
}

/// Re-finds every song of a source playlist on the target service and saves
/// ready-to-import playlist files (M3U with links + CSV) into the output
/// folder. Runs on a worker thread.
pub fn run_transfer(
    url: &str,
    target: &str,
    label: &str,
    dir: &Path,
    skip: &[String],
    progress: &dyn Fn(&str),
) -> Result<(String, PathBuf), String> {
    progress("Reading the source playlist\u{2026}");
    let (name, tracks) = fetch_import(url)?;
    if tracks.is_empty() {
        return Err("The source link holds no songs.".into());
    }
    let out = dir.join("Transfers").join(sanitize(&name));
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let mut m3u = String::from("#EXTM3U\n");
    // Songs the target had no match for, with a search link each, so the
    // playlist can be completed by hand instead of losing them silently.
    let mut unfound = String::from("#EXTM3U\n");
    let mut csv = String::from("Title,Artist,Link\n");
    let mut exact = 0usize;
    let mut closest = 0usize;
    let mut missed = 0usize;
    let mut already = 0usize;
    let total = tracks.len();
    for (i, t) in tracks.iter().enumerate() {
        if skip.iter().any(|k| k == &crate::memory::key(t)) {
            already += 1;
            continue;
        }
        progress(&format!(
            "Matching {}/{} on {}: {}",
            i + 1,
            total,
            label,
            t.display()
        ));
        match transfer_match(t, target) {
            Ok((link, hit)) => {
                if hit {
                    exact += 1;
                } else {
                    closest += 1;
                }
                m3u.push_str(&format!(
                    "#EXTINF:{},{}\n{}\n",
                    t.duration,
                    t.display(),
                    link
                ));
                csv.push_str(&format!(
                    "{},{},{}\n",
                    csv_field(&t.title),
                    csv_field(&t.artist),
                    link
                ));
            }
            Err(_) => {
                missed += 1;
                let link = search_link(target, t).unwrap_or_default();
                unfound.push_str(&format!(
                    "#EXTINF:{},{}\n{}\n",
                    t.duration,
                    t.display(),
                    link
                ));
                csv.push_str(&format!(
                    "{},{},{}\n",
                    csv_field(&t.title),
                    csv_field(&t.artist),
                    link
                ));
            }
        }
    }
    fs::write(out.join("transfer.m3u"), &m3u).map_err(|e| e.to_string())?;
    fs::write(out.join("transfer.csv"), &csv).map_err(|e| e.to_string())?;
    if missed > 0 {
        fs::write(out.join("not-found.m3u"), &unfound).map_err(|e| e.to_string())?;
    }
    let mut summary = format!(
        "Matched {exact} of {total} songs on {label}{}. Saved transfer.m3u and transfer.csv in {}.",
        [
            if closest > 0 { format!(", {closest} closest matches") } else { String::new() },
            if missed > 0 { format!(", {missed} not found") } else { String::new() },
            if already > 0 { format!(", {already} already converted") } else { String::new() },
        ]
        .concat(),
        out.display()
    );
    if missed > 0 {
        summary.push_str(
            " The songs that weren't found are in not-found.m3u, each with a search link.",
        );
    }
    Ok((summary, out))
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_every_supported_service() {
        for (url, want) in [
            ("https://open.spotify.com/playlist/x", "spotify"),
            ("spotify:playlist:abc", "spotify"),
            ("https://music.apple.com/us/album/y", "apple"),
            ("https://music.youtube.com/playlist?list=z", "youtube"),
            ("https://youtu.be/abcdefghijk", "youtube"),
            ("https://www.deezer.com/us/playlist/9", "deezer"),
            ("https://listen.tidal.com/album/1", "tidal"),
            ("https://music.amazon.com/playlists/x", "amazon"),
            ("https://play.qobuz.com/album/2", "qobuz"),
            ("https://www.pandora.com/playlist/x", "pandora"),
            ("https://www.iheart.com/playlist/x", "iheart"),
            ("https://soundcloud.com/artist/sets/list", "soundcloud"),
            ("https://label.bandcamp.com/album/thing", "bandcamp"),
            ("https://soundcloud.com/artist/song", "soundcloud"),
        ] {
            assert_eq!(service_of(url), Some(want), "{url}");
        }
        assert_eq!(service_of("https://example.com/x"), None);
    }

    #[test]
    fn reads_a_song_title_out_of_a_link_when_the_page_will_not_speak() {
        for (url, want) in [
            (
                "https://www.qobuz.com/us-en/album/hotel-california-eagles/0075993125240",
                "hotel california eagles",
            ),
            (
                "https://www.qobuz.com/gb-en/track/harder-better-faster-stronger/3135556",
                "harder better faster stronger",
            ),
            (
                "https://soundcloud.com/octobersveryown/drake-hotline-bling",
                "drake hotline bling",
            ),
            (
                "https://tidal.com/browse/track/77645588?u=1",
                "",
            ),
        ] {
            assert_eq!(url_words(url), want, "{url}");
        }
    }

    #[test]
    fn spots_a_short_share_link() {
        assert!(is_short_link("https://spotify.link/2FQ0nA1"));
        assert!(is_short_link("https://open.spotify.app.link/x"));
        assert!(!is_short_link("https://open.spotify.com/track/x"));
        assert!(!is_short_link("https://example.com"));
    }

    #[test]
    fn takes_a_title_out_of_the_page_header() {
        let html = "<html><head><title>Eagles - Hotel California | TIDAL</title></head></html>";
        assert_eq!(html_title(html).as_deref(), Some("Eagles - Hotel California | TIDAL"));
        // A bare service name names no song.
        assert_eq!(html_title("<title>Amazon Music</title>"), None);
    }

    #[test]
    fn tidies_escaped_letters_out_of_a_title() {
        assert_eq!(
            decode_entities("The Pot Smoker&#39;s Song &amp; more"),
            "The Pot Smoker's Song & more"
        );
        assert_eq!(decode_entities("a & b"), "a & b");
    }

    #[test]
    fn reads_one_song_out_of_a_public_embed_page() {
        let data: Value = serde_json::from_str(
            r#"{"props":{"pageProps":{"state":{"data":{"entity":{
                "type":"track","title":"Never Gonna Give You Up",
                "id":"4cOdK2wGLETKBW3PvgPWqT","duration":213573,
                "artists":[{"name":"Rick Astley"}],
                "audioPreview":{"url":"https://cdn/p.mp3"}}}}}}}"#,
        )
        .unwrap();
        let w = parse_spotify_embed_entity(&data).expect("one song");
        assert_eq!(w.title, "Never Gonna Give You Up");
        assert_eq!(w.artist, "Rick Astley");
        assert_eq!(w.duration, 213);
        assert_eq!(w.page, "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT");
        assert!(w.preview.is_some());

        // A playlist page has no single entity of its own.
        let list: Value = serde_json::from_str(r#"{"props":{"pageProps":{"state":{"data":{}}}}}"#).unwrap();
        assert!(parse_spotify_embed_entity(&list).is_none());
    }

    #[test]
    fn tries_previews_last_and_never_gives_up_early() {
        let mut t = WebTrack::blank("Hello".into(), "Adele".into(), "spotify", "https://x/y".into());
        t.preview = Some("https://cdn/preview.mp3".into());
        t.free_url = Some(("https://cdn/full.flac".into(), "flac"));
        let list = candidates(&t);
        assert!(matches!(list.first(), Some(Source::Stream(..))));
        assert!(matches!(list.last(), Some(Source::Preview(_))));
        assert!(list.iter().any(|s| matches!(s, Source::Search(_))));

        // A YouTube track keeps its own page first, before searches.
        let mut yt = WebTrack::blank("Song".into(), String::new(), "youtube", "https://youtu.be/id".into());
        yt.preview = Some("https://cdn/p.mp3".into());
        let list = candidates(&yt);
        assert!(matches!(list.first(), Some(Source::Page(_))));
        assert!(matches!(list.last(), Some(Source::Preview(_))));

        // Distinct temp names, so songs never share a working file.
        assert_ne!(temp_stem(&t), temp_stem(&yt));
        assert!(!temp_stem(&t).contains(['/', ':']));
    }

    #[test]
fn finds_the_bundled_javascript_engine() {
        assert!(
            deno_path().is_some(),
            "deno must sit next to the app for YouTube downloads"
        );
    }


    /// Network test: set SOUNDLOOM_NET=1 to run it.
    #[test]
    fn saves_a_song_after_the_first_source_dies() {
        if std::env::var("SOUNDLOOM_NET").is_err() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("soundloom-save-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut t = WebTrack::blank("Hello".into(), "Adele".into(), "spotify", "https://open.spotify.com/track/x".into());
        t.free_url = Some(("https://example.invalid/gone.mp3".into(), "mp3"));
        t.preview = None;
        let saved = fetch_and_convert(&t, &dir, 0, "192k", &|_| {}).expect("the search fallback should save it");
        let size = fs::metadata(&saved.path).map(|m| m.len()).unwrap_or(0);
        assert!(size > 200_000, "saved file too small: {size}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn locates_before_searching_and_tries_a_found_copy_first() {
        let mut t = WebTrack::blank("Hello".into(), "Adele".into(), "spotify", "https://x/y".into());
        t.found = Some(Found {
            url: "https://youtu.be/abcdefghijk".into(),
            title: "Adele - Hello (Audio)".into(),
            via: "the Apple catalogue".into(),
            duration: 295,
        });
        let list = candidates(&t);
        assert!(
            matches!(list.first(), Some(Source::Located(_))),
            "a copy the locator found must be tried first"
        );
        let locate = list.iter().position(|s| matches!(s, Source::Locate)).unwrap();
        let search = list.iter().position(|s| matches!(s, Source::Search(_))).unwrap();
        assert!(locate < search, "the locator must run before loose searches");
    }

    #[test]
    fn scores_the_real_upload_above_covers_and_karaoke() {
        let real = upload_score("Hello", "Adele", "Adele - Hello (Audio)");
        let cover = upload_score("Hello", "Adele", "Hello - Adele (Boyce Avenue cover)");
        let karaoke = upload_score("Hello", "Adele", "Adele - Hello (Karaoke Version)");
        assert!(real >= 35, "{real}");
        assert!(real > cover, "{real} vs {cover}");
        assert!(real > karaoke, "{real} vs {karaoke}");
        assert_eq!(upload_score("Hello", "Adele", "Rolling in the Deep"), 0);
    }

    #[test]
    fn catalogue_entries_match_on_title_artist_and_length() {
        let mut t = WebTrack::blank("Hello".into(), "Adele".into(), "spotify", "x".into());
        t.duration = 295;
        let exact = SongFact {
            title: "Hello".into(),
            artist: "Adele".into(),
            album: "25".into(),
            art: None,
            duration: 295,
            via: "the Apple catalogue",
        };
        let karaoke = SongFact {
            title: "Hello (Karaoke)".into(),
            artist: "The Karaoke Crew".into(),
            album: String::new(),
            art: None,
            duration: 290,
            via: "the Deezer catalogue",
        };
        let other = SongFact {
            title: "Rolling in the Deep".into(),
            artist: "Adele".into(),
            album: String::new(),
            art: None,
            duration: 228,
            via: "the Deezer catalogue",
        };
        let good = fact_score(&t, &exact);
        assert!(good > 80, "{good}");
        assert!(good > fact_score(&t, &karaoke));
        assert!(good > fact_score(&t, &other));
    }

    #[test]
    fn reads_audio_length_for_the_wrong_copy_check() {
        let p = std::env::temp_dir().join(format!("soundloom-len-{}.wav", std::process::id()));
        let ok = std::process::Command::new(crate::ffmpeg_path())
            .args(["-v", "error", "-f", "lavfi", "-i", "sine=duration=3", "-y"])
            .arg(&p)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            return;
        }
        assert_eq!(audio_seconds(&p), Some(3));
        let _ = fs::remove_file(&p);
    }

    /// Network test: set SOUNDLOOM_NET=1 to run it.
    #[test]
    fn live_locator_finds_a_full_copy() {
        if std::env::var("SOUNDLOOM_NET").is_err() {
            return;
        }
        let t = WebTrack::blank("Hello".into(), "Adele".into(), "spotify", "x".into());
        let (located, found) = locate(&t).expect("the locator should find a copy");
        assert!(found.url.contains("watch?v="), "{}", found.url);
        assert!(found.duration > 200, "{}", found.duration);
        assert!(located.album.to_lowercase().contains("25"), "{}", located.album);
        assert!(located.art.is_some(), "the catalogue should offer cover art");
        assert!(upload_score(&located.title, &located.artist, &found.title) >= 35);
    }

    /// Network test: set SOUNDLOOM_NET=1 to run it. Typed words become one
    /// exact catalogue song, ready for the downloader; a song link keeps its song.
    #[test]
    #[ignore]
    fn live_finds_one_song_from_words() {
        if std::env::var("SOUNDLOOM_NET").is_err() {
            return;
        }
        let t = find_one("Massive Attack - Teardrop").unwrap();
        assert_eq!(t.artist, "Massive Attack");
        assert!(t.title.to_lowercase().contains("teardrop"));
        assert!(t.duration > 120, "the catalogue supplies the length");
        assert!(t.preview.is_some(), "a preview is kept as the last fallback");
        let one = find_one("https://www.youtube.com/watch?v=u7K72X4eo_s").unwrap();
        assert_eq!(one.service, "youtube");
        assert!(!one.title.is_empty());
    }

    /// Network test: set SOUNDLOOM_NET=1 to run it. A share link from each
    /// service that used to answer 403, or that carries no title at all, must
    /// still name its song.
    #[test]
    #[ignore]
    fn live_share_links_name_their_song() {
        if std::env::var("SOUNDLOOM_NET").is_err() {
            return;
        }
        for (link, want) in [
            (
                "https://www.qobuz.com/us-en/album/hotel-california-eagles/0075993125240",
                "eagles",
            ),
            ("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT", "rick astley"),
            ("https://tidal.com/track/77645588", "neil diamond"),
            (
                "https://music.apple.com/us/album/love-me-do/1440833098?i=1440833334",
                "beatles",
            ),
            ("https://www.deezer.com/track/3135556", "daft punk"),
            ("https://youtu.be/dQw4w9WgXcQ", ""),
            (
                "https://soundcloud.com/octobersveryown/drake-hotline-bling",
                "drake",
            ),
            ("https://audiomack.com/drake/song/hotline-bling", ""),
        ] {
            match find_one(link) {
                Ok(t) => {
                    println!("OK  {link} -> {:?} by {:?}", t.title, t.artist);
                    assert!(!t.title.is_empty(), "{link} named no song");
                    if !want.is_empty() {
                        assert!(
                            format!("{} {}", t.title, t.artist).to_lowercase().contains(want),
                            "{link} gave {:?} by {:?}",
                            t.title,
                            t.artist
                        );
                    }
                }
                Err(e) => panic!("{link} failed: {e}"),
            }
        }
    }

    /// Network test: set SOUNDLOOM_NET=1 to run it. A converted MP3 must come
    /// out with its cover art framed the way Windows reads it.
    #[test]
    #[ignore]
    fn live_saved_mp3_carries_readable_cover_art() {
        if std::env::var("SOUNDLOOM_NET").is_err() {
            return;
        }
        let t = find_one("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT").unwrap();
        let dir = std::env::temp_dir().join(format!("soundloom-art-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let out = super::tests::save_for_test(&t, &dir).unwrap();
        let bytes = fs::read(&out).unwrap();
        assert_eq!(bytes[3], 3, "ID3 should be 2.3 for Windows");
        let at = bytes.windows(4).position(|w| w == b"APIC").expect("no cover art");
        let mut i = at + 4 + 4 + 2 + 1;
        while bytes[i] != 0 {
            i += 1;
        }
        assert_eq!(bytes[i + 1], 3, "picture should be typed as the front cover");
        println!("saved {} with cover art", out.display());
        let _ = fs::remove_dir_all(&dir);
    }

    /// Network test: set SOUNDLOOM_NET=1 to run it. Five songs of different
    /// ages and spellings; the locator should place nearly all of them.
    #[test]
    #[ignore]
    fn live_locator_finds_most_songs() {
        if std::env::var("SOUNDLOOM_NET").is_err() {
            return;
        }
        let mut found = 0;
        for (title, artist) in [
            ("Hello", "Adele"),
            ("Redbone", "Childish Gambino"),
            ("Dreams", "Fleetwood Mac"),
            ("Teardrop", "Massive Attack"),
            ("Bohemian Rhapsody", "Queen"),
            ("Astronaut in the Ocean", "Masked Wolf"),
            ("Breezeblocks", "alt-J"),
            ("Cranes in the Sky", "Solange"),
        ] {
            let t = WebTrack::blank(title.into(), artist.into(), "spotify", "x".into());
            match locate(&t) {
                Ok((_, f)) => {
                    found += 1;
                    println!("{artist} - {title}: {} ({})", f.title, f.via);
                }
                Err(e) => println!("{artist} - {title}: MISS {e}"),
            }
        }
        assert!(found >= 6, "only {found} of 8 songs located");
    }

    /// Network test: set SOUNDLOOM_NET=1 to run it. A song whose service
    /// stream is locked must still save in full through the locator.
    #[test]
    #[ignore]
    fn live_song_downloads_through_the_locator() {
        if std::env::var("SOUNDLOOM_NET").is_err() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("soundloom-locate-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let t = WebTrack::blank("Redbone".into(), "Childish Gambino".into(), "spotify", "x".into());
        let saved = fetch_and_convert(&t, &dir, 0, "192k", &|s| println!("{s}"))
            .expect("the locator should save a full copy");
        assert!(!saved.preview, "a full copy was located, not a preview");
        let secs = audio_seconds(&saved.path).unwrap_or(0);
        assert!(secs > 150, "only {secs} seconds were saved");
        let name = saved.path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.to_lowercase().contains("redbone"), "{name}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitizes_file_names_for_windows() {        assert_eq!(sanitize("AC/DC: \"Back? In Black\" "), "AC DC Back In Black");
        assert_eq!(sanitize("   "), "song");
        assert_eq!(sanitize("ok.mp3"), "ok.mp3");
        assert_eq!(sanitize("x".repeat(120).as_str()).chars().count(), 80);
    }

    #[test]
    fn slices_balanced_json_after_marker() {
        let html = r#"<html><script id="d">var data = {"a":{"b":"}quote{\"x\"}"},"c":[1,2]};</script>"#;
        let v = json_after(html, "var data = ").unwrap();
        assert_eq!(v["a"]["b"], "}quote{\"x\"}");
        assert_eq!(v["c"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn reads_metadata_and_og_tags() {
        let html = r#"<meta property="og:title" content="Song &amp; Dance by The Band | TIDAL">"#;
        assert_eq!(
            meta_content(html, "og:title").as_deref(),
            Some("Song & Dance by The Band | TIDAL")
        );
        let cleaned = clean_og(&meta_content(html, "og:title").unwrap());
        assert_eq!(cleaned, "Song & Dance by The Band");
        let (title, artist) = split_by_artist(&cleaned);
        assert_eq!(title, "Song & Dance");
        assert_eq!(artist, "The Band");
    }

    #[test]
    fn parses_youtube_playlist_renderer() {
        let data: Value = serde_json::from_str(
            r#"{"contents":{"twoColumnBrowseResultsRenderer":{"tabs":[{"tabRenderer":{"content":{"sectionListRenderer":{"contents":[{"itemSectionRenderer":{"contents":[{"playlistVideoListRenderer":{"contents":[{"playlistVideoRenderer":{"videoId":"abcdefghijk","title":{"runs":[{"text":"One"}]},"shortBylineText":{"runs":[{"text":"The Band"}]},"lengthSeconds":"210"}},{"playlistVideoRenderer":{"videoId":"00000000000","title":{"runs":[{"text":"[Private video]"}]},"shortBylineText":{"runs":[{"text":"X"}]},"lengthSeconds":"9"}},{"playlistVideoRenderer":{"videoId":"lmnopqrstuv","title":{"simpleText":"Two"},"shortBylineText":{"runs":[{"text":"DJ - Topic"}]},"lengthText":{"simpleText":"1:05"}}}]}}]}}]}}}}]}}}"#,
        )
        .unwrap();
        let (name, tracks) = parse_youtube_playlist(&data, "abc");
        assert_eq!(name, "YouTube playlist");
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].title, "One");
        assert_eq!(tracks[0].duration, 210);
        assert_eq!(tracks[0].page, "https://www.youtube.com/watch?v=abcdefghijk");
        assert_eq!(tracks[1].duration, 65);
        assert_eq!(tracks[1].artist, "DJ");
    }

    #[test]
    fn a_playlist_that_repeats_a_song_keeps_both_copies() {
        // The person counted 134 rows on the service; the app showed 133
        // because one song was listed twice and got merged away.
        let twice = r#"{"contents":[{"playlistVideoListRenderer":{"contents":[
            {"playlistVideoRenderer":{"videoId":"abcdefghijk","title":{"runs":[{"text":"One"}]},"shortBylineText":{"runs":[{"text":"The Band"}]},"lengthSeconds":"210"}},
            {"playlistVideoRenderer":{"videoId":"lmnopqrstuv","title":{"runs":[{"text":"Two"}]},"shortBylineText":{"runs":[{"text":"The Band"}]},"lengthSeconds":"100"}},
            {"playlistVideoRenderer":{"videoId":"abcdefghijk","title":{"runs":[{"text":"One"}]},"shortBylineText":{"runs":[{"text":"The Band"}]},"lengthSeconds":"210"}}
        ]}}]}"#;
        let data: Value = serde_json::from_str(twice).unwrap();
        let (_, tracks) = parse_youtube_playlist(&data, "abc");
        assert_eq!(tracks.len(), 3, "a repeat must survive");
        assert_eq!(tracks[0].page, tracks[2].page);
    }

    #[test]
    fn a_spotify_page_read_twice_is_not_listed_twice_but_its_own_repeat_is() {
        // n > 0 means "a second read of the same page", which is merged; two
        // entries in one list mean the person really put the song there twice.
        let list = serde_json::json!([
            {"title": "One", "subtitle": "The Band", "uri": "spotify:track:aaaaaaaaaaaaaaaaaaaaaa", "duration": 1000},
            {"title": "One", "subtitle": "The Band", "uri": "spotify:track:aaaaaaaaaaaaaaaaaaaaaa", "duration": 1000}
        ]);
        let mut tracks = Vec::new();
        for (n, l) in [&list, &list].iter().enumerate() {
            for t in l.as_array().unwrap() {
                let w = parse_spotify_embed_track(t).unwrap();
                let again = n > 0
                    && tracks
                        .iter()
                        .any(|x: &WebTrack| x.title == w.title && x.artist == w.artist);
                if !again {
                    tracks.push(w);
                }
            }
        }
        assert_eq!(tracks.len(), 2);
    }

    #[test]
    fn parses_youtube_search_results() {
        let data: Value = serde_json::from_str(
            r#"{"contents":{"twoColumnSearchResultsRenderer":{"primaryContents":{"sectionListRenderer":{"contents":[{"itemSectionRenderer":{"contents":[
                {"videoRenderer":{"videoId":"firstresult","title":{"runs":[{"text":"First"}]},"lengthText":{"simpleText":"3:00"}}},
                {"videoRenderer":{"title":{"runs":[{"text":"channel header, no id"}]}}},
                {"videoRenderer":{"videoId":"live","title":{"runs":[{"text":"Live now"}]}}}
            ]}}]}}}}}"#,
        )
        .unwrap();
        assert_eq!(parse_youtube_results(&data).as_deref(), Some("firstresult"));
    }

    #[test]
    fn parses_apple_serialized_data() {
        let data: Value = serde_json::from_str(
            r#"[{"data":{"sections":[{"items":[
                {"kind":"track","payload":{"name":"Alpha","artistName":"Singer","durationMillis":150000,"albumName":"LP","url":"https://music.apple.com/track/1"}},
                {"kind":"track","payload":{"name":"Alpha","artistName":"Singer","durationMillis":150000}},
                {"kind":"other","payload":{"name":"not a track"}}
            ]}]}}]"#,
        )
        .unwrap();
        let tracks = parse_apple(&data, "https://music.apple.com/pl");
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].title, "Alpha");
        assert_eq!(tracks[0].duration, 150);
        assert_eq!(tracks[0].service, "apple");
    }

    #[test]
    fn parses_deezer_api_payloads() {
        let data: Value = serde_json::from_str(
            r#"{"title":"Mix","tracks":{"data":[
                {"id":10,"title":"Song","duration":201,"artist":{"name":"Band"},"album":{"title":"LP"},"preview":"https://cdns-preview.dzcdn.net/10.mp3","link":"https://www.deezer.com/track/10"},
                {"title":""}
            ]}}"#,
        )
        .unwrap();
        let (name, tracks) = parse_deezer(&data, "playlist", "https://www.deezer.com/playlist/1").unwrap();
        assert_eq!(name, "Mix");
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].artist, "Band");
        assert_eq!(tracks[0].preview.as_deref(), Some("https://cdns-preview.dzcdn.net/10.mp3"));
        assert_eq!(tracks[0].page, "https://www.deezer.com/track/10");
    }

    #[test]
    fn parses_bandcamp_tralbum_attribute() {
        let html = r#"<body data-tralbum="{&quot;artist&quot;:&quot;Label Band&quot;,&quot;current&quot;:{&quot;title&quot;:&quot;Cool EP&quot;},&quot;trackinfo&quot;:[{&quot;title&quot;:&quot;Intro&quot;,&quot;duration&quot;:61.2,&quot;file&quot;:{&quot;mp3-128&quot;:&quot;https://t4.bcbits.com/stream/1&quot;}},{&quot;title&quot;:&quot;Outro&quot;,&quot;duration&quot;:null,&quot;file&quot;:{}}]}">"#;
        let v = attr_json(html, "data-tralbum").unwrap();
        let (name, tracks) = parse_bandcamp(&v, "https://label.bandcamp.com/album/cool-ep").unwrap();
        assert_eq!(name, "Cool EP");
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].artist, "Label Band");
        assert_eq!(
            tracks[0].free_url.as_ref().map(|(u, _)| u.as_str()),
            Some("https://t4.bcbits.com/stream/1")
        );
        assert!(tracks[1].free_url.is_none());
    }

    #[test]
    fn parses_schema_org_recordings() {
        let data: Value = serde_json::from_str(
            r#"{"@type":"MusicPlaylist","name":"Set","track":[
                {"@type":"MusicRecording","name":"Track A","byArtist":{"name":"Artist A"},"duration":"PT2M30S"},
                {"@type":"MusicRecording","name":"Track B","byArtist":["Artist B1","Artist B2"],"duration":"PT1H2S"}
            ]}"#,
        )
        .unwrap();
        let mut out = Vec::new();
        collect_recordings(&data, "soundcloud", "https://soundcloud.com/x", &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].artist, "Artist A");
        assert_eq!(out[0].duration, 150);
        assert_eq!(out[1].artist, "Artist B1, Artist B2");
        assert_eq!(out[1].duration, 3602);
    }

    #[test]
    fn durations_come_from_clock_and_iso_text() {
        assert_eq!(parse_hms("3:04"), 184);
        assert_eq!(parse_hms("1:02:03"), 3723);
        assert_eq!(iso_duration("PT2M30S"), 150);
        assert_eq!(iso_duration("PT45S"), 45);
        assert_eq!(iso_duration("PT1H"), 3600);
    }

    #[test]
    fn spotify_tracks_keep_page_links_and_durations() {
        let v: Value = serde_json::from_str(
            r#"{"name":"Song","artists":[{"name":"Band"}],"album":{"name":"LP"},"duration_ms":234000,"external_urls":{"spotify":"https://open.spotify.com/track/abc"}}"#,
        )
        .unwrap();
        let t = parse_spotify_track(&v, "spotify", "fallback").unwrap();
        assert_eq!(t.display(), "Band - Song");
        assert_eq!(t.duration, 234);
        assert_eq!(t.page, "https://open.spotify.com/track/abc");
        assert!(t.free_url.is_none());
    }

    #[test]
    fn spotify_list_pages_are_read_in_full() {
        let item: Value = serde_json::from_str(
            r#"{"itemV2":{"__typename":"TrackResponseWrapper","data":{"__typename":"Track","name":"Stars","uri":"spotify:track:0KZi2EIPlUGzm75Mcp9MGo","trackDuration":{"totalMilliseconds":201000},"artists":{"items":[{"profile":{"name":"Anne Wilson"}},{"profile":{"name":"Guest"}}]},"albumOfTrack":{"name":"REBEL","coverArt":{"sources":[{"url":"https://i.scdn.co/image/small"},{"url":"https://i.scdn.co/image/big"}]}}}}}"#,
        )
        .unwrap();
        let t = parse_spotify_content(&item["itemV2"]).unwrap();
        assert_eq!(t.display(), "Anne Wilson, Guest - Stars");
        assert_eq!(t.duration, 201);
        assert_eq!(t.album, "REBEL");
        assert_eq!(t.page, "https://open.spotify.com/track/0KZi2EIPlUGzm75Mcp9MGo");
        assert_eq!(t.art.as_deref(), Some("https://i.scdn.co/image/big"));
        let show: Value = serde_json::from_str(
            r#"{"data":{"__typename":"Episode","name":"Talk","uri":"spotify:episode:x"}}"#,
        )
        .unwrap();
        assert!(parse_spotify_content(&show).is_none());
    }

    #[test]
    #[ignore]
    fn live_spotify_playlist_arrives_past_fifty() {
        // A public 50-song list still arrives whole and a long one is walked
        // to its end; both are what the person's missing songs depend on.
        // One list is over a hundred songs: the import must walk past the
        // public page's 50 rather than stop there.
        let (name, tracks) = spotify_import(
            "https://open.spotify.com/playlist/37i9dQZF1DWXRqgorJj26U",
        )
        .expect("playlist should import");
        assert!(!name.is_empty());
        assert!(tracks.len() > 150, "only {} songs arrived", tracks.len());
    }

    #[test]
    fn query_params_decode_spaces() {
        assert_eq!(
            query_param("https://www.youtube.com/watch?v=abcdefghijk&list=PL-1_x", "v").as_deref(),
            Some("abcdefghijk")
        );
        assert_eq!(
            query_param("https://x.io/watch?list=A%2Bb", "list").as_deref(),
            Some("A+b")
        );
    }

    #[test]
    fn a_song_that_cannot_be_re_found_still_gets_a_search_link() {
        let t = WebTrack::blank("Teardrop".into(), "Massive Attack".into(), "spotify", String::new());
        let link = search_link("youtube", &t).expect("a YouTube search link");
        assert!(link.starts_with("https://www.youtube.com/results?search_query="));
        assert!(link.contains("Massive"));
        assert!(search_link("deezer", &t).is_some_and(|l| l.contains("deezer.com/search")));
        assert!(search_link("apple", &t).is_some_and(|l| l.starts_with("https://music.apple.com")));
        assert!(search_link("nope", &t).is_none());
    }

    #[test]
    fn transfer_helpers_normalize_and_escape() {
        assert_eq!(norm("Héllo, World! 123"), "helloworld123");
        assert_eq!(csv_field("plain"), "\"plain\"");
        assert_eq!(csv_field("say \"hi\", ok"), "\"say \"\"hi\"\", ok\"");
        assert_eq!(
            clean_itunes_url("https://music.apple.com/us/album/x/1?i=2&uo=4"),
            "https://music.apple.com/us/album/x/1?i=2"
        );
        let mut t = WebTrack::blank("Song".into(), String::new(), "spotify", "p".into());
        assert_eq!(track_query(&t), "Song");
        t.artist = "Band".into();
        assert_eq!(track_query(&t), "Band - Song");
        t.title = "Song (Remaster)".into();
        assert_eq!(track_query(&t), "Band - Song");
        t.title = "Band - Song (Official Video)".into();
        assert_eq!(track_query(&t), "Band - Song");
        t.art = Some("//f4.bcbits.com/img/a1.jpg".into());
        let art = cover_url(&t, None).unwrap();
        assert_eq!(art, "https://f4.bcbits.com/img/a1.jpg");
    }

    /// Live probe - run with `cargo test -- --ignored`. Checks the transfer
    /// matcher and the artwork catalogue against the real services.
    #[test]
    #[ignore]
    fn live_transfer_matcher_and_artwork_catalogue() {
        let t = WebTrack {
            title: "Hello".into(),
            artist: "Adele".into(),
            album: String::new(),
            duration: 295,
            service: "spotify",
            page: String::new(),
            free_url: None,
            preview: None,
            art: None,
            found: None,
                    video: false,
                    };
        let (link, exact) = transfer_match(&t, "apple").unwrap();
        assert!(link.contains("music.apple.com"), "{link}");
        assert!(exact, "{link}");
        let (link, exact) = transfer_match(&t, "deezer").unwrap();
        assert!(link.contains("deezer.com"), "{link}");
        assert!(exact, "{link}");
        let (link, _) = transfer_match(&t, "youtube").unwrap();
        assert!(link.contains("youtube.com/watch"), "{link}");
        let it = itunes_lookup("Hello", "Adele - Hello").unwrap();
        assert_eq!(it["trackName"], "Hello");
        assert!(it["artworkUrl100"]
            .as_str()
            .unwrap()
            .contains("mzstatic.com"));
        let art = get(&bigger_cover(it["artworkUrl100"].as_str().unwrap()), &[]).unwrap();
        assert!(art.len() >= 1024 && image_kind(&art).is_some());
    }

    /// Live end-to-end transfer - run with `cargo test -- --ignored`.
    /// Transfers one real YouTube song into a Deezer playlist file.
    #[test]
    #[ignore]
    fn live_transfer_writes_playlist_files() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("transfer-live-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (summary, out) = run_transfer(
            "https://www.youtube.com/watch?v=YQHsXMglC9A",
            "deezer",
            "Deezer",
            &dir,
            &[],
            &|s| println!("{s}"),
        )
        .unwrap();
        println!("{summary}");
        let m3u = fs::read_to_string(out.join("transfer.m3u")).unwrap();
        let csv = fs::read_to_string(out.join("transfer.csv")).unwrap();
        assert!(m3u.starts_with("#EXTM3U"));
        assert!(m3u.contains("deezer.com/track/"), "{m3u}");
        assert!(csv.contains("Hello"), "{csv}");
        assert!(summary.contains("Matched 1 of 1"), "{summary}");
        let _ = fs::remove_dir_all(&dir);
    }

    /// Live download - run with `cargo test -- --ignored`. Downloads a real
    /// YouTube song to MP3 and checks the tags and cover art landed in it.
    #[test]
    #[ignore]
    fn live_youtube_download_keeps_song_info() {
        let (_, tracks) = fetch_import("https://www.youtube.com/watch?v=YQHsXMglC9A").unwrap();
        assert_eq!(tracks.len(), 1);
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("dl-live-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let saved = fetch_and_convert(&tracks[0], &dir, 0, "128k", &|s| println!("{s}")).unwrap();
        let out = saved.path;
        println!("saved {}", out.display());
        let tags = engine()
            .args(["-v", "error", "-i"])
            .arg(&out)
            .args(["-f", "ffmetadata", "-"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&tags.stdout).into_owned();
        println!("{text}");
        assert!(text.to_lowercase().contains("artist=adele"), "{text}");
        assert!(text.to_lowercase().starts_with(";ffmetadata"), "{text}");
        assert!(
            text.to_lowercase().contains("title=adele - hello"),
            "{text}"
        );
        assert!(text.to_lowercase().contains("album=25"), "{text}");
        let pic = dir.join("pic.jpg");
        engine().args(["-v", "error", "-i"]).arg(&out).arg(&pic).output().unwrap();
        let size = fs::metadata(&pic).map(|m| m.len()).unwrap_or(0);
        assert!(size > 2000, "no cover art in the mp3 ({size} bytes)");
        let _ = fs::remove_dir_all(&dir);
    }
}
