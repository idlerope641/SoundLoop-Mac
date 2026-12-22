use super::*;
use std::collections::HashMap;
fn fields(line: &str, sep: char) -> Vec<String> {
    let mut cols = vec![String::new()];
    let mut quote = false;
    let mut iter = line.chars().peekable();
    while let Some(c) = iter.next() {
        if c == '"' {
            if quote && iter.peek() == Some(&'"') {
                iter.next();
                cols.last_mut().unwrap().push(c);
            } else {
                quote = !quote;
            }
        } else if c == sep && !quote {
            cols.push(String::new());
        } else {
            cols.last_mut().unwrap().push(c);
        }
    }
    cols
}
fn key(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

pub(super) fn select(path: &Path, files: &mut [Track]) -> Result<String, String> {
    if fs::metadata(path).map_or(true, |m| m.len() > 8 * 1024 * 1024) {
        return Err("Choose a readable playlist under 8 MB.".into());
    }
    let text = decode_playlist(&fs::read(path).map_err(|e| e.to_string())?);
    apply(&text, files)
}
pub(super) fn apply(text: &str, files: &mut [Track]) -> Result<String, String> {
    let mut lines = text.split(['\r', '\n']).filter(|l| !l.trim().is_empty());
    let header = lines.next().ok_or("The export is empty.")?;
    let sep = ['\t', ';', ',']
        .into_iter()
        .max_by_key(|&s| fields(header, s).len())
        .unwrap();
    let cols = fields(header, sep);
    let title = cols
        .iter()
        .position(|s| {
            matches!(
                key(s).as_str(),
                "title" | "tracktitle" | "song" | "trackname" | "track" | "name" | "songname" | "songtitle" | "tracknametitle"
            )
        })
        .ok_or("Choose an export with a Title or Track Name column.")?;
    let artist = cols.iter().position(|s| {
        matches!(
            key(s).as_str(),
            "artist" | "artists" | "artistname" | "artistsname" | "artistnames" | "artistsnames" | "trackartist" | "trackartists" | "artisttitle"
        )
    });
    let mut index = HashMap::<String, Option<usize>>::new();
    for (i, t) in files.iter().enumerate() {
        let stem = t.path.file_stem().unwrap_or_default().to_string_lossy();
        let clean = stem
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .trim_start_matches([' ', '.', '-', '_']);
        for name in [stem.as_ref(), clean] {
            if name.is_empty() || (name == clean && stem.ends_with(clean) && stem.strip_suffix(clean).is_some_and(|prefix| !prefix.is_empty() && prefix.chars().all(|c| c.is_ascii_digit()))) { continue; }
            let slot = index.entry(key(name)).or_insert(Some(i));
            if *slot != Some(i) {
                *slot = None;
            }
        }
    }
    let mut hits = HashMap::new();
    let mut missed = 0;
    for line in lines {
        let row = fields(line, sep);
        let song = row.get(title).map(|s| key(s)).unwrap_or_default();
        let who = artist
            .and_then(|a| row.get(a))
            .map(|s| key(s))
            .unwrap_or_default();
        if song.is_empty() {
            missed += 1;
            continue;
        }
        let lead = artist.and_then(|a| row.get(a))
            .and_then(|s| s.split(';').next()).map(|s| key(s)).unwrap_or_default();
        let found = [format!("{who}{song}"), format!("{song}{who}"),
            format!("{lead}{song}"), format!("{song}{lead}"), song]
            .iter()
            .find_map(|k| index.get(k).copied().flatten());
        if let Some(i) = found {
            let rank = hits.len();
            hits.entry(files[i].path.clone()).or_insert(rank);
        } else {
            missed += 1;
        }
    }
    if hits.is_empty() {
        return Err(
            "No unique matches. Add audio files named Title or Artist - Title first.".into(),
        );
    }
    files.sort_by_key(|t| hits.get(&t.path).copied().unwrap_or(usize::MAX));
    for t in files.iter_mut() {
        t.include = hits.contains_key(&t.path);
    }
    Ok(format!("Selected {} tracks in playlist order. {missed} unmatched rows. Review before converting.",hits.len()))
}
#[test]
fn follows_first_occurrence_and_matches_lead_artist() {
    let mut tracks = ["One.wav", "Unused.wav", "Band - Two.flac"].map(|s| Track {
        path: s.into(), result: None, include: true, web: None, phase: None, preview: false, locate_note: None, lock: None, dest: None, progress: 0.0,
    });
    apply("Title,Artists\nTwo,Band;Guest\nOne,Band\nTwo,Band", &mut tracks).unwrap();
    assert_eq!(tracks[0].path, PathBuf::from("Band - Two.flac"));
    assert_eq!(tracks[1].path, PathBuf::from("One.wav"));
    assert!(!tracks[2].include);
}
#[test]
fn matches_export() {
    let mut tracks = ["01 Artist - Some, Song.mp3", "Other.flac", "Other.wav"].map(|s| Track {
        path: s.into(),
        result: None,
        include: true,
        web: None,
        phase: None, preview: false, lock: None,
        locate_note: None,
        dest: None,
        progress: 0.0,
    });
    apply(
        "Track Name,Artist Name(s)\n\"Some, Song\",Artist\nOther,X",
        &mut tracks,
    )
    .unwrap();
    assert_eq!(tracks.each_ref().map(|t| t.include), [true, false, false]);
    assert!(apply("Title\tArtist\nMissing\tTest", &mut tracks).is_err());
    assert!(tracks[0].include);
}

pub(super) fn spotify(path: &Path) -> Result<Vec<(String,String)>,String> {
    if fs::metadata(path).map_or(true, |m| m.len()>32*1024*1024) {
        return Err("Choose a readable Spotify playlist export under 32 MB.".into());
    }
    let out = Command::new("powershell.exe").cfg_quiet()
        .env("SOUNDLOOM_EXPORT",path)
        .args(["-NoProfile","-NonInteractive","-Command",r#"
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$data=ConvertFrom-Json -InputObject ([IO.File]::ReadAllText($env:SOUNDLOOM_EXPORT))
foreach ($list in $data.playlists) {
  '>'+([string]$list.name -replace '[\r\n]',' ')
  foreach ($item in $list.items) {
    if ($item.track.trackName) {
      $title=([string]$item.track.trackName -replace '[\r\n]',' ').Replace('"','""')
      $artist=([string]$item.track.artistName -replace '[\r\n]',' ').Replace('"','""')
      '"'+$title+'","'+$artist+'"'
    }
  }
}
"#]).output().map_err(|_| "Windows couldn't open the Spotify export.")?;
    let mut lists=Vec::new();
    if out.status.success() {
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            if let Some(name)=line.strip_prefix('>') {
                lists.push((name.to_owned(),String::from("Title,Artist\n")));
            } else if let Some((_,csv))=lists.last_mut() {
                csv.push_str(line);
                csv.push('\n');
            }
        }
    }
    lists.retain(|(_,csv)|csv.lines().count()>1);
    if lists.is_empty(){Err("No songs found. Choose a Playlist JSON file from your extracted Spotify account data.".into())}else{Ok(lists)}
}

#[test]
fn spotify_export_lists() {
    let path=PathBuf::from("target/spotify-example.json");
    fs::write(&path,r#"{"playlists":[{"name":"Mix","items":[{"track":{"trackName":"One, Two","artistName":"Band"}}]}]}"#).unwrap();
    let lists=spotify(&path).unwrap();
    assert_eq!(lists[0].0,"Mix");
    assert_eq!(lists[0].1,"Title,Artist\n\"One, Two\",\"Band\"\n");
}
#[test]
fn tab_export_windows_and_classic_line_breaks() {
    let mut tracks = ["01 River.wav","1979.flac","Band - Night.wav"].map(|s| Track {
        path:s.into(), result:None, include:true, web:None, phase:None, preview:false, locate_note:None, lock:None, dest: None, progress: 0.0,
    });
    apply("Name\tArtist\rNight\tBand\rRiver\tSinger\r", &mut tracks).unwrap();
    assert_eq!(tracks[0].path, PathBuf::from("Band - Night.wav"));
    assert!(tracks[1].include);
    assert!(!tracks[2].include);
    apply("Song Title,Track Artist\r\n1979,Group", &mut tracks).unwrap();
    assert!(tracks[0].include);
}
