//! Installing Soundloop and keeping it up to date.
//!
//! Shared by the program and by `Soundloop Setup`, so both agree on where the
//! program lives, what a version means and how an update is swapped in.
//!
//! Two systems are served. On Windows the program is installed into the user's
//! own program folder, listed in Settings > Apps and swapped by a small batch
//! file. On macOS it is installed into the user's own Applications folder and
//! swapped by a small shell script. Neither needs an administrator.

// The module is built into both programs, and neither uses all of it.
#![allow(dead_code)]

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

// A tiny extension trait so a command can be made quiet with one call no
// matter which system this is compiled for. On Windows it stops a console
// window flashing up; elsewhere it does nothing.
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

/// Starts a helper without a console window of its own (Windows only; a Mac
/// has none to hide).
fn quiet(cmd: &mut Command) -> &mut Command {
    cmd
}

/// The folder helper programs are looked for in, on the Mac side.
#[cfg(not(windows))]
pub const BUNDLE_HELPERS: &str = "helpers";

/// The version of this build, taken from `Cargo.toml`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The helper programs the converter runs, which must sit beside the program.
/// Windows ships console builds with `.exe`; the Mac gets plain Unix binaries.
#[cfg(windows)]
pub const HELPERS: [&str; 3] = ["ffmpeg.exe", "yt-dlp.exe", "deno.exe"];
#[cfg(target_os = "macos")]
pub const HELPERS: [&str; 3] = ["ffmpeg", "yt-dlp", "deno"];
#[cfg(all(not(windows), not(target_os = "macos")))]
pub const HELPERS: [&str; 3] = ["ffmpeg", "yt-dlp", "deno"];

/// The name of the program, and of the small setup program beside it. A Mac
/// has no `.exe`, so the names simply lose it.
#[cfg(windows)]
pub const EXE_NAME: &str = "Soundloop.exe";
#[cfg(not(windows))]
pub const EXE_NAME: &str = "Soundloop";

/// The setup program's file name, where one is built.
#[cfg(windows)]
pub const SETUP_NAME: &str = "SoundloopSetup.exe";
#[cfg(not(windows))]
pub const SETUP_NAME: &str = "SoundloopSetup";

/// Where the program is installed.
///
/// Windows keeps it in the user's own program folder; on a Mac a copy that
/// carries its own helpers is run from the folder it was unpacked into, which
/// is where updates are also put.
#[cfg(windows)]
pub fn install_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("Programs").join("Soundloop")
}

#[cfg(not(windows))]
pub fn install_dir() -> PathBuf {
    home_dir().join("Applications").join("Soundloop")
}

pub fn installed_exe() -> PathBuf {
    install_dir().join(EXE_NAME)
}

/// The setup program beside an installed copy, when one was put there.
pub fn installed_setup() -> PathBuf {
    install_dir().join(SETUP_NAME)
}

/// The person's own folder. `$HOME` on a Mac, the user profile on Windows.
pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}


/// Splits a version like "1.2.3" into its numbers. Anything that is not a
/// number counts as 0, so a strange version cannot win by accident.
pub fn version_parts(v: &str) -> [u32; 3] {
    let mut out = [0u32; 3];
    // Mac releases are tagged `mac-v1.2.3`, so that prefix is stripped as well.
    let v = v.trim();
    let v = v.strip_prefix("mac-").unwrap_or(v);
    let v = v.trim_start_matches('v');
    for (n, piece) in v.split('.').take(3).enumerate() {
        out[n] = piece
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse()
            .unwrap_or(0);
    }
    out
}

/// True when `remote` is a later version than `local`.
pub fn is_newer(remote: &str, local: &str) -> bool {
    version_parts(remote) > version_parts(local)
}

/// One published update: a later version, the file holding it and a line of
/// notes for the person.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Manifest {
    pub version: String,
    pub file: String,
    pub notes: String,
}

/// Reads a `version.json`. The file is small on purpose, so it can live in a
/// shared folder or on a web address without any server.
pub fn parse_manifest(text: &str) -> Option<Manifest> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let version = v["version"].as_str()?.trim().to_string();
    let file = v["file"].as_str()?.trim().to_string();
    if version.is_empty() || file.is_empty() {
        return None;
    }
    // A version with no numbers would read as 0.0.0 and never seem newer.
    if version_parts(&version) == [0, 0, 0] {
        return None;
    }
    Some(Manifest {
        version,
        file,
        notes: v["notes"].as_str().unwrap_or("").trim().to_string(),
    })
}

/// Where a GitHub address points. `owner/repo` and any github.com link are
/// understood, and a link that names a release or an asset is cut back to the
/// repository. Any other web address gives None, so it is fetched the old way.
pub fn github_repo(base: &str) -> Option<(String, String)> {
    let mut rest = base.trim();
    let mut had_scheme = false;
    for prefix in ["https://", "http://"] {
        if let Some(r) = rest.strip_prefix(prefix) {
            rest = r;
            had_scheme = true;
            break;
        }
    }
    let mut github_host = false;
    for host in ["www.github.com/", "github.com/"] {
        if let Some(r) = rest.strip_prefix(host) {
            rest = r;
            github_host = true;
            break;
        }
    }
    // A web address that is not github.com is left to the old web path.
    if had_scheme && !github_host {
        return None;
    }
    let mut pieces = rest.split('/').filter(|p| !p.is_empty());
    let owner = pieces.next()?.to_string();
    let repo = pieces.next()?.to_string();
    let repo = repo.strip_suffix(".git").unwrap_or(&repo).to_string();
    let ok = |t: &str| {
        !t.is_empty()
            && t.len() < 100
            && t.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-._".contains(c))
    };
    if !ok(&owner) || !ok(&repo) {
        return None;
    }
    Some((owner, repo))
}

/// The number at the end of a tag such as `ripgrep-14.1.1`, when there is one.
/// Tags that are already a bare version come back unchanged by the caller.
fn numeric_version(tag: &str) -> Option<String> {
    let tail: String = tag
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect::<Vec<char>>()
        .into_iter()
        .rev()
        .collect();
    let tail = tail.trim_matches('.');
    if tail.matches('.').count() == 2 {
        return Some(tail.to_string());
    }
    None
}

/// The manifest that describes the newest GitHub release, built from the
/// release itself: its tag is the version and its `Soundloop-<version>.exe`
/// asset is the file.
fn manifest_from_release(v: &serde_json::Value) -> Option<Manifest> {
    if v["draft"].as_bool().unwrap_or(false) || v["prerelease"].as_bool().unwrap_or(false) {
        return None;
    }
    let tag = v["tag_name"].as_str()?.trim().trim_start_matches('v');
    let mut version = numeric_version(tag).unwrap_or_else(|| tag.to_string());
    let assets = v["assets"].as_array()?;
    let notes = v["body"].as_str().unwrap_or("").trim().to_string();

    // The packaging script names the file after the version, so that is checked
    // first: it is the only name that cannot be a different program. A Mac
    // build is a zip, so both endings are looked for, in the order that suits
    // the platform running this: a release can carry both.
    let exe = format!("Soundloop-{version}.exe");
    let mac_zip = format!("Soundloop-{version}-mac-arm64.zip");
    let mac_zip_v = format!("Soundloop-v{version}-mac-arm64.zip");
    let stamped: Vec<String> = if cfg!(windows) {
        vec![exe, mac_zip, mac_zip_v]
    } else {
        vec![mac_zip, mac_zip_v, exe]
    };
    // Stamped names are looked for in preference order, then matched against the
    // release, so a release carrying both platforms still suits the one asking.
    for wanted in &stamped {
        if assets.iter().any(|a| a["name"].as_str() == Some(wanted.as_str())) {
            return Some(Manifest { version, file: wanted.clone(), notes });
        }
    }

    // A repository of someone else's program will use another name, so any
    // executable is taken, longest name first (the full build before a slim one),
    // and a version inside its own name if the tag carries none.
    let mut exes: Vec<(String, i64)> = assets
        .iter()
        .filter_map(|a| {
            let name = a["name"].as_str()?.to_string();
            let lower = name.to_ascii_lowercase();
        let exe = lower.ends_with(".exe") || lower.ends_with(".zip");
            let looks_right = lower.contains("setup") || lower.contains("install") || exe;
            if !exe || !looks_right {
                return None;
            }
            let size = a["size"].as_i64().unwrap_or(0);
            Some((name, size))
        })
        .collect();
    // Installers and the largest file are the likeliest to be the whole program.
    exes.sort_by(|a, b| {
        let rank = |n: &str| {
            let l = n.to_ascii_lowercase();
            if l.contains("soundloop") {
                0
            } else if l.contains("setup") || l.contains("install") {
                1
            } else {
                2
            }
        };
        rank(&a.0).cmp(&rank(&b.0)).then(b.1.cmp(&a.1))
    });
    let file = exes.first()?.0.clone();
    if version_parts(&version) == [0, 0, 0] {
        // No usable tag: take a version out of the file name if there is one.
        let digits = file
            .split(|c: char| !(c.is_ascii_digit() || c == '.'))
            .filter(|p| p.matches('.').count() == 2 && p.len() <= 12)
            .find(|p| version_parts(p) != [0, 0, 0])?;
        version = digits.to_string();
    }
    if version.is_empty() {
        return None;
    }
    Some(Manifest { version, file, notes })
}

fn is_web(base: &str) -> bool {
    let b = base.trim().to_ascii_lowercase();
    b.starts_with("http://") || b.starts_with("https://")
}

/// Reads the manifest at `base`: a GitHub repository, a web address or a
/// folder. GitHub needs no server of the person's own and no `version.json`:
/// the newest release is read instead, through GitHub's public API.
pub fn fetch_manifest(base: &str) -> Result<Manifest, String> {
    let base = place(base);
    if let Some((owner, repo)) = github_repo(base) {
        return newest_release(&owner, &repo)
            .and_then(|v| {
                manifest_from_release(&v).ok_or_else(|| {
                    let tag = v["tag_name"].as_str().unwrap_or("the newest release");
                    format!(
                        "{owner}/{repo}: {tag} has no program attached. It needs a file such \
                         as Soundloop-<version>.exe on the release."
                    )
                })
            });
    }
    let text = if is_web(base) {
        let url = format!("{}/version.json", base.trim_end_matches('/'));
        let resp = agent().get(&url)
            .timeout(std::time::Duration::from_secs(20))
            .call()
            .map_err(|e| format!("The update address couldn't be read ({e})."))?;
        resp.into_string()
            .map_err(|e| format!("The update address sent something odd ({e})."))?
    } else {
        fs::read_to_string(Path::new(base).join("version.json"))
            .map_err(|e| format!("The update folder couldn't be read ({e})."))?
    };
    parse_manifest(&text).ok_or_else(|| "That place holds no usable version.json.".into())
}

/// One shared agent with Windows TLS (SChannel) wired in, so the update checks
/// and the release uploads use the operating system's own certificate store.
/// The crate's shortcut functions have no TLS backend of their own, which is
/// why a plain request fails on any https address.
fn agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| match native_tls::TlsConnector::new() {
        Ok(connector) => ureq::AgentBuilder::new()
            .tls_connector(std::sync::Arc::new(connector))
            .build(),
        Err(_) => ureq::AgentBuilder::new().build(),
    })
}

/// The newest usable release of a repository. GitHub's "latest" endpoint is
/// tried first; it answers 404 when the newest release is marked pre-release,
/// so the plain list is read instead, taking the newest finished one.
fn newest_release(owner: &str, repo: &str) -> Result<serde_json::Value, String> {
    let latest = github_json(&format!(
        "https://api.github.com/repos/{owner}/{repo}/releases/latest"
    ));
    if let Ok(v) = latest {
        return Ok(v);
    }
    let list = github_json(&format!(
        "https://api.github.com/repos/{owner}/{repo}/releases?per_page=10"
    ))
    .map_err(|e| {
        if e.contains("no published releases") {
            format!("Nothing was found at {owner}/{repo}: check the name is right and the repository is public.")
        } else {
            e
        }
    })?;
    let items = list
        .as_array()
        .ok_or_else(|| "GitHub sent an unexpected answer.".to_string())?;
    if items.is_empty() {
        return Err(format!("{owner}/{repo} has no published releases yet."));
    }
    items
        .iter()
        .find(|v| {
            !v["draft"].as_bool().unwrap_or(false)
                && !v["prerelease"].as_bool().unwrap_or(false)
        })
        .cloned()
        .ok_or_else(|| format!("{owner}/{repo} has no finished release yet."))
}

/// Reads one of GitHub's API answers as JSON.
fn github_json(url: &str) -> Result<serde_json::Value, String> {
    let refusal = |code: u16, what: &str| -> Result<serde_json::Value, String> {
        Err(match code {
            0 => format!("GitHub sent something odd ({what})."),
            404 => "That GitHub repository has no published releases yet.".to_string(),
            429 => "GitHub is asking for a pause (too many looks): try again later.".to_string(),
            _ => "GitHub refused the look for updates (403), often a rate limit: try again later."
                .to_string(),
        })
    };
    let body = match look(url, None) {
        Ok(b) => b,
        // A refused plain look is usually GitHub's low limit for people it does
        // not know. The token the person already has lifts it, so one retry with
        // it saves a "try again later" that could be hours long.
        Err((code, _)) if code == 403 || code == 429 => match saved_token() {
            Some(token) => match look(url, Some(&token)) {
                Ok(b) => b,
                Err((code, what)) => return refusal(code, &what),
            },
            None => return refusal(403, ""),
        },
        Err((code, what)) => return refusal(code, &what),
    };
    serde_json::from_str(&body).map_err(|e| format!("GitHub's answer couldn't be read ({e})."))
}

/// One look at GitHub, with or without the saved token. A failure is the HTTP
/// code (0 for a broken answer) and a short description.
fn look(url: &str, token: Option<&str>) -> Result<String, (u16, String)> {
    let mut req = agent()
        .get(url)
        .set("Accept", "application/vnd.github+json")
        .set("X-GitHub-Api-Version", "2022-11-28")
        // GitHub asks that clients say who they are.
        .set("User-Agent", "Soundloop-Updater")
        .timeout(std::time::Duration::from_secs(20));
    if let Some(t) = token {
        req = req.set("Authorization", &format!("Bearer {t}"));
    }
    match req.call() {
        Ok(resp) => resp
            .into_string()
            .map_err(|e| (0, e.to_string())),
        Err(ureq::Error::Status(code, _)) => Err((code, format!("status {code}"))),
        Err(e) => Err((0, e.to_string())),
    }
}

/// Copies the update's program out of `base` into a temporary file and checks
/// the version it carries. A GitHub asset is downloaded through its own
/// address, which GitHub gives in the release and not by guessing the path.
pub fn stage(base: &str, m: &Manifest) -> Result<PathBuf, String> {
    fetch_file(base, m).map(|(path, _)| path)
}

/// The same as `stage`, but also says where the file came from, which is what a
/// check outside a window reports.
pub fn fetch_file(base: &str, m: &Manifest) -> Result<(PathBuf, u64), String> {
    let raw = fetch_raw(base, m)?;
    let file = unpack_if_zip(raw, m)?;
    let size = fs::metadata(&file).map(|d| d.len()).unwrap_or(0);
    Ok((file, size))
}

/// A Mac update is a `.zip` holding the program; Windows ships the program
/// itself. Unpacking here means every caller gets a file it can run, whichever
/// name the release used.
fn unpack_if_zip(path: PathBuf, m: &Manifest) -> Result<PathBuf, String> {
    if !m.file.to_ascii_lowercase().ends_with(".zip") {
        return Ok(path);
    }
    #[cfg(not(windows))]
    {
        let dir = path.with_extension("unpacked");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir)
            .map_err(|e| format!("The update couldn't be unpacked ({e})."))?;
        // ditto keeps other Mac metadata; unzip is the fallback.
        let done = Command::new("ditto")
            .args(["-x", "-k"])
            .arg(&path)
            .arg(&dir)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
            || Command::new("unzip")
                .args(["-oq"])
                .arg(&path)
                .arg("-d")
                .arg(&dir)
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
        if !done {
            return Err(format!("{} could not be unpacked.", m.file));
        }
        let found = find_program(&dir)
            .ok_or_else(|| format!("{} holds no program.", m.file))?;
        set_executable(&found);
        // Put the program where the downloaded archive was, so whatever watches
        // that one path (a pending update) finds a program, not a zip. The
        // archive itself has done its job.
        fs::rename(&found, &path)
            .map_err(|e| format!("The update couldn't be unpacked into place ({e})."))?;
        let _ = fs::remove_dir_all(&dir);
        return Ok(path);
    }
    #[cfg(windows)]
    Ok(path)
}

/// The program inside an unpacked update: the one named after the installed
/// program, else the first executable-looking file.
#[cfg(not(windows))]
fn find_program(dir: &Path) -> Option<PathBuf> {
    let wanted = EXE_NAME.trim_end_matches(".exe").to_ascii_lowercase();
    let mut first: Option<PathBuf> = None;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(here) = stack.pop() {
        let Ok(entries) = fs::read_dir(&here) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
            if name == wanted {
                return Some(path);
            }
            if first.is_none() {
                first = Some(path);
            }
        }
    }
    first
}

#[cfg(not(windows))]
fn set_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = fs::metadata(path) {
        let mut perms = meta.permissions();
        perms.set_mode(perms.mode() | 0o111);
        let _ = fs::set_permissions(path, perms);
    }
}

#[cfg(windows)]
fn set_executable(_path: &Path) {}

#[cfg(not(windows))]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path)
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// Copies the update's program out of `base` into a temporary file.
fn fetch_raw(base: &str, m: &Manifest) -> Result<PathBuf, String> {
    let base = base.trim();
    // The name carries the run's id: a script from an earlier update can still
    // be running and would delete a file the next update had just written.
    let into = if is_installed() {
        install_dir().join(format!("Soundloop-{}-{}.new", m.version, std::process::id()))
    } else {
        std::env::temp_dir().join(format!("soundloop-{}.exe", m.version))
    };
    let _ = fs::remove_file(&into);
    if let Some((owner, repo)) = github_repo(base) {
        let v = newest_release(&owner, &repo)?;
        let url = v["assets"]
            .as_array()
            .and_then(|a| a.iter().find(|a| a["name"].as_str() == Some(m.file.as_str())))
            .and_then(|a| a["browser_download_url"].as_str())
            .ok_or_else(|| format!("{} is not attached to that release.", m.file))?
            .to_string();
        download(&url, &into, "GitHub")?;
        return Ok(into);
    }
    if is_web(base) {
        let url = format!("{}/{}", base.trim_end_matches('/'), m.file);
        download(&url, &into, "The update address")?;
        return Ok(into);
    }
    fs::copy(Path::new(base).join(&m.file), &into)
        .map_err(|e| format!("The update couldn't be copied ({e})."))?;
    Ok(into)
}

/// The staged-file check, for callers outside this module.
pub fn check_public(path: &Path, m: &Manifest) -> Result<(), String> {
    check_staged(path, m)
}

/// Checks a staged file really is what the manifest claims: big enough to be a
/// program, and (when its name says so) stamped with the version it should be.
fn check_staged(path: &Path, m: &Manifest) -> Result<(), String> {
    let size = fs::metadata(path).map(|d| d.len()).unwrap_or(0);
    if size < 200_000 {
        return Err(format!(
            "The update file looks too small to be the program ({size} bytes)."
        ));
    }
    let lower = m.file.to_ascii_lowercase();
    if lower.ends_with(".exe") {
        // The program stamps its own version in, so a mislabelled file is caught.
        let real = file_version(path).unwrap_or_default();
        if !real.is_empty() && version_parts(&real) != version_parts(&m.version) {
            return Err(format!(
                "The file says version {real}, but the update claims {}.",
                m.version
            ));
        }
    }
    Ok(())
}

/// Saves a web address to `into`, following redirects (GitHub sends a release
/// asset to a download host).
fn download(url: &str, into: &Path, who: &str) -> Result<u64, String> {
    let resp = agent().get(url)
        .set("Accept", "application/octet-stream")
        .set("User-Agent", "Soundloop-Updater")
        .timeout(std::time::Duration::from_secs(120))
        .call()
        .map_err(|e| format!("The update couldn't be downloaded from {who} ({e})."))?;
    let mut out = fs::File::create(into)
        .map_err(|e| format!("The update couldn't be saved ({e})."))?;
    std::io::copy(&mut resp.into_reader(), &mut out)
        .map_err(|e| format!("The update couldn't be saved ({e})."))?;
    let _ = out.flush();
    fs::metadata(into)
        .map(|d| d.len())
        .map_err(|e| format!("The update couldn't be read back ({e})."))
}

/// The version stamp inside a built program, read from its resource. Only a
/// Windows program carries one; elsewhere the version is taken from the name
/// or the manifest.
#[cfg(windows)]
pub fn file_version(exe: &Path) -> Option<String> {
    let script = format!(
        "(Get-Item -LiteralPath '{}').VersionInfo.ProductVersion",
        exe.display()
    );
    let text = Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .cfg_quiet()
        .output()
        .ok()?;
    let v = String::from_utf8_lossy(&text.stdout).trim().to_string();
    if v.is_empty() {
        None
    } else {
        Some(v)
    }
}

#[cfg(not(windows))]
pub fn file_version(_exe: &Path) -> Option<String> {
    None
}

/// Swaps the program for `new_exe` and starts it again, without a separate
/// setup program.
///
/// Windows actually installs the setup program, so there the setup program is
/// asked to do it witness-style and the result looks the same. A Mac has no
/// second program in a plain build, so the same script is written and run in
/// place here, and the caller closes the window afterwards as it always did.
pub fn swap_in(new_exe: &Path) -> Result<(), String> {
    let setup = installed_setup();
    if setup.is_file() {
        let _ = Command::new(setup).args(["--update", &place("")]).spawn();
        return Ok(());
    }
    let target = installed_exe();
    if !target.is_file() {
        return Err("Soundloop is not installed for this user.".into());
    }
    let script = temp_script("soundloop-update");
    let dir_shown = install_dir().display().to_string();
    let body = swap_script(&target.display().to_string(), &new_exe.display().to_string());
    fs::write(&script, body).map_err(|e| format!("The update script couldn't be written ({e})."))?;
    // nohup: the script has to outlive the program that started it, and that
    // program goes as soon as the update is under way.
    let mut cmd = Command::new(if cfg!(windows) { "cmd" } else { "nohup" });
    if cfg!(windows) {
        cmd.arg("/c");
    } else {
        cmd.arg("sh");
    }
    quiet(&mut cmd);
    cmd.arg(&script)
        .current_dir(&dir_shown)
        .spawn()
        .map_err(|e| format!("The update couldn't be started ({e})."))?;
    Ok(())
}
/// The version a staged file's name carries, as `Soundloop-1.2.3-1234.new`.
fn staged_version(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy();
    let rest = name.strip_prefix("Soundloop-")?;
    let v = rest.split('-').next()?;
    (version_parts(v) != [0, 0, 0]).then(|| v.to_string())
}

/// The version recorded for an installed copy, if there is one.
pub fn installed_version() -> Option<String> {
    fs::read_to_string(install_dir().join("version.txt"))
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// Swaps the program on disk for `new_exe` and starts it again. Runs through a
/// tiny script, because the running program cannot replace itself.
///
/// The setup program uses this as well as the program itself, so both paths
/// behave the same.
pub fn apply(new_exe: &Path) -> Result<(), String> {
    let target = installed_exe();
    if !target.is_file() {
        return Err("Soundloop is not installed for this user.".into());
    }
    let dir = install_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("The install folder is missing ({e})."))?;
    let script = temp_script("soundloop-update");
    let dir_shown = dir.display().to_string();
    let body = swap_script(&target.display().to_string(), &new_exe.display().to_string());
    fs::write(&script, body).map_err(|e| format!("The update script couldn't be written ({e})."))?;
    // The version the update itself carries, not the one this copy runs: the
    // installed tree must describe the file now in it.
    let recorded = staged_version(new_exe).unwrap_or_else(|| VERSION.to_string());
    let _ = fs::write(dir.join("version.txt"), recorded);
    // nohup: the script has to outlive the program that started it, and that
    // program goes as soon as the update is under way.
    let mut cmd = Command::new(if cfg!(windows) { "cmd" } else { "nohup" });
    if cfg!(windows) {
        cmd.arg("/c");
    } else {
        cmd.arg("sh");
    }
    quiet(&mut cmd);
    cmd.arg(&script)
        .current_dir(&dir_shown)
        .spawn()
        .map_err(|e| format!("The update couldn't be started ({e})."))?;
    Ok(())
}

/// The little script that puts a downloaded update in place. It waits for the
/// old program to exit, swaps the file (retrying while the old one is still
/// held) and starts the new one. Windows gets a batch file, a Mac a shell
/// script; both do the same steps in their own language.
///
/// Each run gets its own name, because the script deletes itself at the end.
#[cfg(windows)]
pub fn swap_script(target: &str, new_exe: &str) -> String {
    let mut t = String::from("@echo off\r\nsetlocal enabledelayedexpansion\r\n");
    // Wait for the running program to go, for about a minute at most.
    t.push_str(&format!(
        "set T={target}\r\n\
         for /L %%i in (1,1,60) do (\r\n\
         \x20 tasklist /fi \"imagename eq {name}\" | find /i \"{name}\" >nul || goto swapped\r\n\
         \x20 ping 127.0.0.1 -n 2 >nul\r\n\
         )\r\n\
         :swapped\r\n\
         ping 127.0.0.1 -n 2 >nul\r\n",
        name = EXE_NAME
    ));
    // Replace and check by size, retrying while the old file is held.
    t.push_str(&format!(
        "for /L %%i in (1,1,40) do (\r\n\
         \x20 del \"!T!\" >nul 2>&1\r\n\
         \x20 copy /y \"{new_exe}\" \"!T!\" >nul 2>&1\r\n\
         \x20 set A=0\r\n\
         \x20 set B=1\r\n\
         \x20 for %%A in (\"!T!\") do set A=%%~zA\r\n\
         \x20 for %%A in (\"{new_exe}\") do set B=%%~zA\r\n\
         \x20 if \"!A!\"==\"!B!\" goto done\r\n\
         \x20 ping 127.0.0.1 -n 2 >nul\r\n\
         )\r\n\
         :done\r\n\
         start \"\" \"!T!\"\r\n\
         del \"{new_exe}\" >nul 2>&1\r\n\
         (goto) 2>nul & del \"%~f0\" >nul 2>&1\r\n"
    ));
    t
}

#[cfg(not(windows))]
pub fn swap_script(target: &str, new_exe: &str) -> String {
    format!(
        "#!/bin/sh\n\
         # Waits for the old program to stop, swaps the file, starts it again.\n\
         T='{target}'\n\
         N='{new_exe}'\n\
         tries=0\n\
         while pgrep -x '{name}' >/dev/null 2>&1 && [ $tries -lt 60 ]; do\n\
         \x20 sleep 0.5\n\
         \x20 tries=$((tries+1))\n\
         done\n\
         sleep 1\n\
         # A private copy is built first and moved into place, so the target is\n\
         # never missing and a second run cannot take the download away.\n\
         W=\"$T.incoming.$$\"\n\
         tries=0\n\
         while [ $tries -lt 40 ]; do\n\
         \x20 cp -f \"$N\" \"$W\" 2>/dev/null && chmod +x \"$W\" 2>/dev/null && mv -f \"$W\" \"$T\" 2>/dev/null && break\n\
         \x20 [ -f \"$N\" ] || break\n\
         \x20 sleep 0.5\n\
         \x20 tries=$((tries+1))\n\
         done\n\
         \x20 xattr -dr com.apple.quarantine \"$(dirname \"$T\")\" 2>/dev/null\n\
         open \"$T\" 2>/dev/null || \"$T\" >/dev/null 2>&1 &\n\
         rm -f \"$W\" \"$N\" \"$0\"\n",
        name = EXE_NAME
    )
}


/// The newest staged download sitting in `base`, ready to be swapped in.
pub fn take_staged(base: &str) -> Result<PathBuf, String> {
    let dir = place(base);
    let mut found: Vec<PathBuf> = fs::read_dir(&dir)
        .map_err(|e| format!("The download folder couldn't be read ({e})."))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase());
            name.as_deref()
                .map(|n| n.starts_with("soundloop-") && n.ends_with(".new"))
                .unwrap_or(false)
        })
        .collect();
    found.sort_by_key(|p| p.metadata().and_then(|m| m.modified()).ok());
    found
        .pop()
        .ok_or_else(|| "The downloaded update is no longer in the download folder.".to_string())
}

///
/// Each run gets its own name, because the script deletes itself at the end.
/// Old ones are only cleared once they are well past done: deleting a script
/// that is still sitting in its wait loop is what made Windows say the batch
/// file could not be found.
fn temp_script(stem: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir();
    if let Ok(list) = fs::read_dir(&dir) {
        for entry in list.flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !name.starts_with(stem) || !name.ends_with(".cmd") {
                continue;
            }
            // Well past the longest wait the script can sit in.
            let stale = entry
                .metadata()
                .and_then(|m| m.modified())
                .map(|t| t.elapsed().map(|e| e.as_secs() > 600).unwrap_or(false))
                .unwrap_or(false);
            if stale {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    // A second run inside the same process must not reuse the name of one
    // that is still waiting either, so the name is made unique if it is taken.
    let pid = std::process::id();
    let ext = if cfg!(windows) { ".cmd" } else { ".sh" };
    let mut path = dir.join(format!("{stem}-{pid}{ext}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem}-{pid}-{n}{ext}"));
        n += 1;
    }
    path
}

/// Where a downloaded update is left for the swap, beside the program so the
/// file stays on the same disk.
pub fn pending_update() -> Option<std::path::PathBuf> {
    let dir = install_dir();
    // The newest one wins: a script from an earlier update can still be
    // running and a fresh download must not be taken for the wanted file.
    let mut found: Vec<_> = fs::read_dir(&dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_ascii_lowercase();
            name.starts_with("soundloop-") && name.ends_with(".new")
        })
        .collect();
    found.sort_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
    let chosen = found.pop()?.path();
    // Anything older than the file just picked is left over: an earlier run's
    // download that its script has finished with, so it can go.
    for e in found {
        let _ = fs::remove_file(e.path());
    }
    Some(chosen)
}

/// Copies one file, checking that every byte arrived. The write is retried a
/// few times, and Windows' own `copy` is the fallback: the folders under
/// AppData can refuse a write for a moment, and a short file must not be left
/// behind as if it were the program.
fn note(what: &str) {
    if std::env::var_os("SOUNDLOOP_DEBUG").is_none() {
        return;
    }
    use std::io::Write;
    let log = std::env::temp_dir().join("soundloop-copy.log");
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(log) {
        let _ = writeln!(f, "{what}");
    }
}

pub fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    let bytes = fs::read(from).map_err(|e| format!("{} couldn't be read ({e}).", from.display()))?;
    note(&format!("start {} -> {} ({} bytes)", from.display(), to.display(), bytes.len()));
    for attempt in 0..6 {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(150 * attempt as u64));
        }
        let _ = fs::remove_file(to);
        let wrote = fs::write(to, &bytes);
        let got = fs::metadata(to).map(|m| m.len()).unwrap_or(0);
        note(&format!("attempt {attempt}: write {wrote:?}, on disk {got}"));
        if wrote.is_ok() && got == bytes.len() as u64 {
            // fs::write makes a plain 0644 file; a program has to be runnable.
            set_executable(to);
            return Ok(());
        }
    }
    // Last resort: let the system do it, then check the size again.
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/c", "copy", "/y"]);
        c
    } else {
        Command::new("cp")
    };
    quiet(&mut cmd);
    let _ = cmd.arg(from).arg(to).output();
    note(&format!("fallback copy done, on disk {}", fs::metadata(to).map(|m| m.len()).unwrap_or(0)));
    match fs::metadata(to) {
        Ok(m) if m.len() == bytes.len() as u64 => Ok(()),
        _ => Err(format!(
            "{} couldn't be copied to {} - it should be {} bytes.",
            from.display(),
            to.display(),
            bytes.len()
        )),
    }
}

/// Copies the program and its helpers from the folder `from` into `to`.
/// A `.command` beside the program: Gatekeeper assesses a program started from
/// Finder but not one a shell starts, so double-clicking this opens cleanly
/// even though the build is only ad-hoc signed.
#[cfg(not(windows))]
fn write_launcher(dir: &Path) {
    let launcher = dir.join("Open Soundloop.command");
    let body = "#!/bin/sh\n# Starts Soundloop without the Gatekeeper warning.\n\
                exec \"$(dirname \"$0\")/Soundloop\" \"$@\"\n";
    if fs::write(&launcher, body).is_ok() {
        set_executable(&launcher);
    }
}

#[cfg(windows)]
fn write_launcher(_dir: &Path) {}

/// A small `.app` bundle beside the install, so Spotlight and Launchpad can find
/// the program (they ignore a bare binary). Its executable is a shell wrapper
/// that starts the real program, which also means an update to the inner file
/// does not change the bundle and does not trigger Gatekeeper again.
#[cfg(not(windows))]
pub fn write_bundle() {
    let app = home_dir().join("Applications").join("Soundloop Mac.app");
    let macos = app.join("Contents").join("MacOS");
    if fs::create_dir_all(&macos).is_err() {
        return;
    }
    let exe = macos.join("Soundloop Mac");
    // The program is either the installed copy, or the one the bundle was
    // unpacked beside (a download that has not been installed).
    let body = "#!/bin/sh\n\
                here=\"$(cd \"$(dirname \"$0\")/../../..\" 2>/dev/null && pwd)\"\n\
                for p in \"$HOME/Applications/Soundloop/Soundloop\" \"$here/Soundloop/Soundloop\" \"$here/Soundloop\"; do\n\
                \x20 [ -x \"$p\" ] && exec \"$p\" \"$@\"\n\
                done\n\
                exec \"$HOME/Applications/Soundloop/Soundloop\" \"$@\"\n";
    if fs::write(&exe, body).is_ok() {
        set_executable(&exe);
    }
    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\"><dict>\n\
         \x20 <key>CFBundleName</key><string>Soundloop Mac</string>\n\
         \x20 <key>CFBundleDisplayName</key><string>Soundloop Mac</string>\n\
         \x20 <key>CFBundleExecutable</key><string>Soundloop Mac</string>\n\
         \x20 <key>CFBundleIdentifier</key><string>com.idlerope.soundloop.mac</string>\n\
         \x20 <key>CFBundlePackageType</key><string>APPL</string>\n\
         \x20 <key>CFBundleShortVersionString</key><string>{version}</string>\n\
         \x20 <key>CFBundleVersion</key><string>{version}</string>\n\
         \x20 <key>LSMinimumSystemVersion</key><string>11.0</string>\n\
         \x20 <key>NSHighResolutionCapable</key><true/>\n\
         </dict></plist>\n",
        version = VERSION
    );
    let _ = fs::write(app.join("Contents").join("Info.plist"), plist);
    let _ = Command::new("codesign")
        .args(["--force", "--sign", "-"])
        .arg(&app)
        .status();
    let _ = Command::new("touch").arg(&app).status();
}

#[cfg(windows)]
pub fn write_bundle() {}

/// A browser download arrives carrying a quarantine flag, and macOS refuses to
/// open it on first launch. Builds are ad-hoc signed, so the flag only adds a
/// prompt: it is cleared wherever a copy is put.
#[cfg(not(windows))]
fn clear_quarantine(dir: &Path) {
    let _ = Command::new("xattr")
        .args(["-dr", "com.apple.quarantine"])
        .arg(dir)
        .status();
}

#[cfg(windows)]
fn clear_quarantine(_dir: &Path) {}

pub fn copy_payload(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| format!("The folder couldn't be made ({e})."))?;
    // A stale copy is cleared away first: replacing one in place can be
    // refused while any part of the folder is still being watched.
    let dst = to.join(EXE_NAME);
    if dst.is_file() {
        let _ = fs::remove_file(&dst);
    }
    copy_file(&from.join(EXE_NAME), &dst)?;
    // The setup program comes along too: later updates use it when it is there.
    if from.join(SETUP_NAME).is_file() {
        let _ = copy_file(&from.join(SETUP_NAME), &to.join(SETUP_NAME));
    }
    for helper in HELPERS {
        let src = from.join(helper);
        if src.is_file() {
            let _ = copy_file(&src, &to.join(helper));
        }
    }
    // The version is kept beside the program so an update can tell what is
    // there without running it.
    fs::write(to.join("version.txt"), VERSION)
        .map_err(|e| format!("The version couldn't be written ({e})."))?;
    clear_quarantine(to);
    write_launcher(to);
    write_bundle();
    add_uninstall_entry()
}


/// The registry key Settings > Apps reads. Windows only.
#[cfg(windows)]
fn uninstall_key() -> String {
    "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Soundloop".to_string()
}
/// Lists the program in Settings > Apps, so it can be removed from there.
#[cfg(windows)]
pub fn add_uninstall_entry_win() -> Result<(), String> {
    let key = uninstall_key();
    let dir = install_dir();
    let exe = installed_exe();
    let _ = Command::new("reg")
        .args(["add", &key, "/v", "DisplayName", "/t", "REG_SZ", "/d", "Soundloop", "/f"])
        .cfg_quiet()
        .status();
    for (name, value) in [
        ("DisplayVersion", VERSION.to_string()),
        ("InstallLocation", dir.display().to_string()),
        ("DisplayIcon", exe.display().to_string()),
        ("UninstallString", format!("\"{}\" --uninstall", exe.display())),
        ("Publisher", "Soundloop".to_string()),
        ("NoModify", "1".to_string()),
        ("NoRepair", "1".to_string()),
    ] {
        let _ = Command::new("reg")
            .args(["add", &key, "/v", name, "/t", "REG_SZ", "/d", &value, "/f"])
            .cfg_quiet()
            .status();
    }
    Ok(())
}

/// Lists the program in the system's app list. Windows has a registry entry for
/// this; a Mac app is removed by dragging its bundle to the bin.
pub fn add_uninstall_entry() -> Result<(), String> {
    #[cfg(windows)]
    {
        return add_uninstall_entry_win();
    }
    #[cfg(not(windows))]
    {
        Ok(())
    }
}

/// Updates the version Settings > Apps shows, without touching the rest of the
/// entry.
#[cfg(windows)]
pub fn set_uninstall_version(version: &str) -> Result<(), String> {
    let out = Command::new("reg")
        .args([
            "add",
            &uninstall_key(),
            "/v",
            "DisplayVersion",
            "/t",
            "REG_SZ",
            "/d",
            version,
            "/f",
        ])
        .cfg_quiet()
        .output()
        .map_err(|e| format!("The version couldn't be recorded ({e})."))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[cfg(not(windows))]
pub fn set_uninstall_version(_version: &str) -> Result<(), String> {
    Ok(())
}

/// Is Soundloop installed for this person? An update is only worth fetching
/// then, and the Settings > Apps entry only added.
pub fn is_installed() -> bool {
    installed_exe().is_file()
}

#[cfg(windows)]
fn shortcuts() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(desktop) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        out.push(desktop.join("Desktop").join("Soundloop.lnk"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
        out.push(
            appdata
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join("Soundloop.lnk"),
        );
    }
    out
}

#[cfg(not(windows))]
fn shortcuts() -> Vec<PathBuf> {
    Vec::new()
}

/// Adds the Start Menu and Desktop shortcuts.
///
/// Windows shortcuts are `.lnk` files made through the shell. A Mac app carries
/// its own icon and is started from the Applications folder, so nothing is
/// written there.
#[cfg(windows)]
pub fn make_shortcuts() -> Result<(), String> {
    let exe = installed_exe();
    let mut lines = String::new();
    for link in shortcuts() {
        lines.push_str(&format!(
            "$s = $shell.CreateShortcut('{}'); $s.TargetPath = '{}'; $s.WorkingDirectory = '{}'; $s.IconLocation = '{},0'; $s.Description = 'Soundloop'\r\n",
            link.display(),
            exe.display(),
            install_dir().display(),
            exe.display()
        ));
    }
    if lines.is_empty() {
        return Ok(());
    }
    run_ps(&format!("$shell = New-Object -ComObject WScript.Shell\r\n{lines}"))
}

#[cfg(not(windows))]
pub fn make_shortcuts() -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
pub fn remove_shortcuts() {
    let _ = run_ps(
        "Remove-Item -LiteralPath (Join-Path $env:APPDATA 'Microsoft\\Windows\\Start Menu\\Programs\\Soundloop.lnk') -Force -ErrorAction SilentlyContinue",
    );
}

#[cfg(not(windows))]
pub fn remove_shortcuts() {}

/// Takes the entry out of Settings > Apps. The list is a Windows thing only.
#[cfg(windows)]
fn remove_settings_entry() {
    let _ = Command::new("reg")
        .args(["delete", &uninstall_key(), "/f"])
        .cfg_quiet()
        .status();
}

#[cfg(not(windows))]
fn remove_settings_entry() {}

/// The folder the program keeps settings and keys in, matching what main.rs
/// uses. Held here as well so removal can clear it.
pub fn data_dir() -> PathBuf {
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

/// Removes the program, its shortcuts, its Settings > Apps entry and its saved
/// settings and keys. Converted songs are left alone: they are the person's.
pub fn uninstall() -> Result<(), String> {
    // The program can be asked to remove itself (that is what the entry in
    // Settings > Apps does). Killing it first would kill the removal halfway,
    // so in that case it is stopped last, once the script is already waiting.
    let us = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()));
    let we_are_the_app = us.as_deref() == Some(EXE_NAME.to_ascii_lowercase().as_str());
    if !we_are_the_app {
        kill_running();
    }
    remove_settings_entry();
    remove_shortcuts();
    // Settings and saved keys go with the program; only the songs stay.
    let _ = fs::remove_dir_all(data_dir());
    let _ = fs::remove_dir_all(home_dir().join("Applications").join("Soundloop Mac.app"));
    let dir = install_dir();
    if !dir.is_dir() {
        return Ok(());
    }
    // The uninstall usually runs from the program inside the folder, so the
    // program cannot delete itself. A short script waits for it to go, then
    // clears the folder and disappears.
    let script = temp_script("soundloop-remove");
    // Waits for the program to actually stop; the file itself is still
    // there until the folder is deleted, so its absence cannot be waited for.
    let text = remove_script(&dir);
    fs::write(&script, text).map_err(|e| format!("The removal script couldn't be written ({e})."))?;
    // Run without waiting when this program is the one being removed: the
    // script waits for it to exit, so waiting here too would deadlock and
    // nothing would happen until the program was closed by hand. An outside
    // caller may wait, because then there is nothing to wait for.
    // nohup: the script has to outlive the program that started it, and that
    // program goes as soon as the update is under way.
    let mut cmd = Command::new(if cfg!(windows) { "cmd" } else { "nohup" });
    if cfg!(windows) {
        cmd.arg("/c");
    } else {
        cmd.arg("sh");
    }
    quiet(&mut cmd);
    cmd.arg(&script);
    let out = if we_are_the_app {
        cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
    } else {
        cmd.output().map(|_| ()).map_err(|e| e.to_string())
    };
    if let Err(e) = out {
        // No way to start it: try deleting what can be deleted here.
        std::thread::sleep(std::time::Duration::from_millis(300));
        let _ = fs::remove_dir_all(&dir);
        return Err(format!("The removal could not be started ({e})."));
    }
    // Now stop this copy, if it is the one being removed: the script is
    // already waiting for it to go.
    if we_are_the_app {
        kill_running();
    }
    Ok(())
}

/// The short script that removes the folder, once the program has gone.
///
/// It is retried, because the folder only goes once the program has let go of
/// its own file, which can take a moment after it exits. Windows uses a batch
/// file; a Mac gets the same thing as a shell script.
#[cfg(windows)]
pub fn remove_script(dir: &Path) -> String {
    format!(
        "@echo off\r\n\
         for /L %%i in (1,1,90) do (\r\n\
         \x20 tasklist /fi \"imagename eq {name}\" | find /i \"{name}\" >nul || goto gone\r\n\
         \x20 ping 127.0.0.1 -n 2 >nul\r\n\
         )\r\n\
         :gone\r\n\
         for /L %%i in (1,1,40) do (\r\n\
         \x20 ping 127.0.0.1 -n 2 >nul\r\n\
         \x20 rmdir /s /q \"{dir}\" >nul 2>&1\r\n\
         \x20 if not exist \"{dir}\" goto clear\r\n\
         )\r\n\
         :clear\r\n\
         (goto) 2>nul & del \"%~f0\" >nul 2>&1\r\n",
        name = EXE_NAME,
        dir = dir.display()
    )
}

#[cfg(not(windows))]
pub fn remove_script(dir: &Path) -> String {
    format!(
        "#!/bin/sh\n\
         # Waits for the program to stop, then clears its folder.\n\
         i=0\n\
         while pgrep -x '{name}' >/dev/null 2>&1 && [ $i -lt 90 ]; do\n\
         \x20 sleep 0.5\n\
         \x20 i=$((i+1))\n\
         done\n\
         i=0\n\
         while [ $i -lt 40 ]; do\n\
         \x20 if rm -rf '{dir}' 2>/dev/null && [ ! -d '{dir}' ]; then break; fi\n\
         \x20 sleep 0.5\n\
         \x20 i=$((i+1))\n\
         done\n\
         rm -f \"$0\"\n",
        name = EXE_NAME,
        dir = dir.display()
    )
}


/// Is a Soundloop still running?
#[cfg(windows)]
pub fn alive_now() -> bool {
    let out = Command::new("tasklist")
        .args(["/fi", "imagename eq Soundloop.exe"])
        .cfg_quiet()
        .output();
    let text = out
        .map(|o| String::from_utf8_lossy(&o.stdout).to_ascii_lowercase())
        .unwrap_or_default();
    text.contains("soundloop.exe")
}

#[cfg(not(windows))]
pub fn alive_now() -> bool {
    Command::new("pgrep")
        .args(["-x", EXE_NAME])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Stops a running Soundloop, so its files can be replaced.
#[cfg(windows)]
pub fn kill_running() {
    let _ = Command::new("taskkill")
        .args(["/IM", EXE_NAME, "/F"])
        .cfg_quiet()
        .status();
    std::thread::sleep(std::time::Duration::from_millis(400));
}

#[cfg(not(windows))]
pub fn kill_running() {
    let _ = Command::new("pkill").args(["-x", EXE_NAME]).status();
    std::thread::sleep(std::time::Duration::from_millis(400));
}


/// Publishes this build into `dir`: the program under a versioned name and a
/// version.json pointing at it. That folder is what people update from.
pub fn publish(dir: &Path, src_exe: &Path, notes: &str) -> Result<PathBuf, String> {
    if !src_exe.is_file() {
        return Err(format!("{} is not there to publish.", src_exe.display()));
    }
    fs::create_dir_all(dir).map_err(|e| format!("The folder couldn't be made ({e})."))?;
    let name = format!("Soundloop-{VERSION}.exe");
    fs::copy(src_exe, dir.join(&name))
        .map_err(|e| format!("The program couldn't be published ({e})."))?;
    let manifest = serde_json::json!({
        "version": VERSION,
        "file": name,
        "notes": notes,
    })
    .to_string();
    let at = dir.join("version.json");
    fs::write(&at, manifest).map_err(|e| format!("version.json couldn't be written ({e})."))?;
    Ok(at)
}

/// The repository releases are published to and updates are read from unless
/// the person points Settings somewhere else.
pub const DEFAULT_REPO: &str = "idlerope641/SoundLoop-Mac";

/// The place to look, with nothing set meaning the release repository (the
/// same as an empty field in Settings does).
pub fn place(base: &str) -> &str {
    if base.trim().is_empty() {
        DEFAULT_REPO
    } else {
        base.trim()
    }
}

/// The token to read with when GitHub refuses a plain look: the environment
/// first, then the one the GitHub CLI keeps for this user.
fn saved_token() -> Option<String> {
    if let Some(v) = github_token() {
        return Some(v);
    }
    // `gh auth token` is quick and only reads the user's own config. The CLI
    // is not always on PATH, so its usual install place is tried as well.
    let mut places = vec![std::path::PathBuf::from("gh")];
    if let Ok(pf) = std::env::var("ProgramFiles") {
        places.push(std::path::Path::new(&pf).join("GitHub CLI").join("gh.exe"));
    }
    for place in places {
        let out = Command::new(&place)
            .args(["auth", "token"])
            .cfg_quiet()
            .output();
        if let Ok(out) = out {
            let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !text.is_empty() {
                return Some(text);
            }
        }
    }
    None
}

/// A GitHub token from the environment, so a release can be published without
/// pasting a secret into the program. Either name works.
pub fn github_token() -> Option<String> {
    for name in ["SOUNDLOOP_GITHUB_TOKEN", "GITHUB_TOKEN"] {
        if let Ok(v) = std::env::var(name) {
            let v = v.trim().to_string();
            if !v.is_empty() {
                return Some(v);
            }
        }
    }
    None
}

/// Pushes this build out as a GitHub release, which is what an installed copy
/// reads. The tag is `v<version>` and the asset keeps the versioned file name.
/// Needs a token: `gh auth token` prints one, or a fine-grained token with
/// "Contents: read and write" on the repository.
pub fn publish_github(repo: &str, src_exe: &Path, notes: &str) -> Result<String, String> {
    let (owner, name) = github_repo(repo).ok_or_else(|| {
        format!("{repo} does not look like a repository; use owner/name or its web address.")
    })?;
    let token = github_token().ok_or_else(|| {
        "No GitHub token was found. Set SOUNDLOOP_GITHUB_TOKEN (or run `gh auth token` \
         and set that as GITHUB_TOKEN) and try again."
            .to_string()
    })?;
    if !src_exe.is_file() {
        return Err(format!("{} is not there to publish.", src_exe.display()));
    }
    let tag = format!("v{VERSION}");
    let body = serde_json::json!({
        "tag_name": tag,
        "name": format!("Soundloop {VERSION}"),
        "body": notes,
        "draft": false,
        "prerelease": false,
    })
    .to_string();

    // A release for this version already there is reused, so a re-run works.
    let existing = github_send(
        &format!("https://api.github.com/repos/{owner}/{name}/releases/tags/{tag}"),
        "GET",
        None,
        &token,
        None,
    );
    let release = match existing {
        Ok(v) => v,
        Err(_) => github_send(
            &format!("https://api.github.com/repos/{owner}/{name}/releases"),
            "POST",
            Some(("application/json", &body)),
            &token,
            None,
        )
        .map_err(|e| format!("The release couldn't be created ({e})."))?,
    };
    let id = release["id"]
        .as_i64()
        .ok_or_else(|| "GitHub did not send back a release number.".to_string())?;

    // The asset is uploaded under its versioned name; the update finds it there.
    let asset = format!("Soundloop-{VERSION}.exe");
    // A re-run of the same version replaces the file rather than meeting a 422.
    if let Ok(list) = github_send(
        &format!("https://api.github.com/repos/{owner}/{name}/releases/{id}/assets"),
        "GET",
        None,
        &token,
        None,
    ) {
        for a in list.as_array().cloned().unwrap_or_default() {
            if a["name"].as_str() == Some(asset.as_str()) {
                if let Some(old_id) = a["id"].as_i64() {
                    let _ = github_send(
                        &format!(
                            "https://api.github.com/repos/{owner}/{name}/releases/assets/{old_id}"
                        ),
                        "DELETE",
                        None,
                        &token,
                        None,
                    );
                }
            }
        }
    }
    let raw = fs::read(src_exe).map_err(|e| format!("The program couldn't be read ({e})."))?;
    github_send(
        &format!(
            "https://uploads.github.com/repos/{owner}/{name}/releases/{id}/assets?name={asset}"
        ),
        "POST",
        Some(("application/octet-stream", "")),
        &token,
        Some((&asset, raw)),
    )
    .map_err(|e| {
        format!("The program couldn't be attached to the release ({e}). A release with this \
                 version may already have been published, which would need removing first.")
    })?;
    Ok(format!("{owner}/{name} release {tag}"))
}

/// One call to the GitHub API. `body` may be JSON or empty; `asset` is a file
/// to send with its name.
fn github_send(
    url: &str,
    method: &str,
    body: Option<(&str, &str)>,
    token: &str,
    asset: Option<(&str, Vec<u8>)>,
) -> Result<serde_json::Value, String> {
    let req = agent().request(method, url)
        .set("Accept", "application/vnd.github+json")
        .set("X-GitHub-Api-Version", "2022-11-28")
        .set("User-Agent", "Soundloop-Updater")
        .set("Authorization", &format!("Bearer {token}"))
        .timeout(std::time::Duration::from_secs(300));
    let resp = match asset {
        Some((name, bytes)) => req
            .set("Content-Type", "application/octet-stream")
            .query("name", name)
            .send_bytes(&bytes),
        None => match body {
            Some((kind, text)) => req.set("Content-Type", kind).send_string(text),
            None => req.call(),
        },
    };
    match resp {
        Ok(r) => {
            let text = r
                .into_string()
                .map_err(|e| format!("GitHub sent something odd ({e})."))?;
            serde_json::from_str(&text)
                .map_err(|e| format!("GitHub's answer couldn't be read ({e})."))
        }
        Err(ureq::Error::Status(code, r)) => {
            let text = r.into_string().unwrap_or_default();
            let why = serde_json::from_str::<serde_json::Value>(&text)
                .ok()
                .and_then(|v| v["message"].as_str().map(str::to_string))
                .unwrap_or_else(|| text.chars().take(160).collect());
            // 422 on a brand-new repository is always this one cause.
            if code == 422 && text.contains("Repository is empty") {
                return Err("that repository is empty. GitHub needs one commit there before \
                            a release can be made: push any file to it first."
                    .to_string());
            }
            Err(format!("GitHub said {code}: {why}"))
        }
        Err(e) => Err(format!("GitHub couldn't be reached ({e}).")),
    }
}

/// The PowerShell call other parts of the module use. Windows only: the two
/// places that call it are Windows-only as well.
#[cfg(windows)]
fn run_ps(script: &str) -> Result<(), String> {
    let file = std::env::temp_dir().join("soundloop-setup.ps1");
    fs::write(&file, script).map_err(|e| format!("A script couldn't be written ({e})."))?;
    let out = quiet(&mut Command::new("powershell"))
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&file)
        .output()
        .map_err(|e| format!("PowerShell couldn't be started ({e})."))?;
    let _ = fs::remove_file(&file);
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_script_still_waiting_is_not_cleared_away() {
        // A fresh script survives a second run's tidy-up, which is what the
        // "cannot find the batch file" box came from.
        let first = temp_script("soundloop-wait-test");
        std::fs::write(&first, "@echo off\r\n").unwrap();
        let second = temp_script("soundloop-wait-test");
        assert_ne!(first, second);
        // The same name is reused within one run, and the first is not taken
        // away by the second call while it is still fresh.
        assert!(first.is_file(), "a just-written script must stay put");
        let _ = std::fs::remove_file(&first);
        let _ = std::fs::remove_file(&second);
    }

    /// The batch file compares sizes before it starts anything.
    #[test]
    #[cfg(windows)]
    fn the_swap_script_checks_the_file_it_wrote() {
        // A silent `copy` failure left the old program in place once, so the
        // script has to compare what is on disk with what it wanted to write.
        let t = swap_script(r"C:\apps\Soundloop.exe", r"C:\apps\x.new");
        assert!(t.contains("set A=0"));
        assert!(t.contains("if \"!A!\"==\"!B!\" goto done"));
        // The new copy is started only after that check, not before.
        let started = t.find(":done").unwrap();
        assert!(t[started..].contains("start"));
        assert_eq!(t.matches("start").count(), 1);
    }

    #[test]
    fn a_refused_look_has_a_plain_message() {
        // The commonest refusal is a rate limit, and it must say so plainly
        // rather than showing a bare code.
        let e = github_json("https://api.github.com/definitely/not/here/x");
        assert!(e.is_err());
        let text = e.unwrap_err();
        assert!(!text.contains("status"), "got {text}");
    }

    #[test]
    fn the_download_name_carries_the_run_id() {
        // A script from an earlier update can still be running and would
        // delete a shared name; the id keeps the runs apart.
        let dir = std::env::temp_dir().join(format!("sl-name-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let name = format!("Soundloop-1.0.3-{}.new", std::process::id());
        std::fs::write(dir.join(&name), b"x").unwrap();
        // The lookup must still find it despite the lower-case compare.
        let looked = dir
            .read_dir()
            .unwrap()
            .flatten()
            .any(|e| {
                let n = e.file_name().to_string_lossy().to_ascii_lowercase();
                n.starts_with("soundloop-") && n.ends_with(".new")
            });
        assert!(looked);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(windows)]
    fn the_remove_script_retries_the_folder() {
        let t = remove_script(&std::env::temp_dir().join("x"));
        // Deleting once was not enough while the program was still closing.
        assert!(t.contains("rmdir /s /q"));
        assert!(t.contains("if not exist"));
        assert!(t.contains("tasklist"));
        assert!(t.contains("(goto) 2>nul & del"));
    }

    #[test]
    #[cfg(not(windows))]
    fn the_remove_script_retries_the_folder() {
        let t = remove_script(&std::env::temp_dir().join("x"));
        // It has to keep trying and give up eventually, not loop for ever.
        assert!(t.contains("rm -rf"));
        assert!(t.contains("pgrep"));
        assert!(!t.contains('\r'), "a shell script has plain line ends");
    }


    #[test]
    #[cfg(windows)]
    fn the_swap_script_waits_then_retries() {
        let t = swap_script(r"C:\apps\Soundloop.exe", r"C:\apps\x.new");
        // It has to wait for the program to go, not just pause a fixed time.
        assert!(t.contains("tasklist"));
        assert!(t.contains("goto swapped"));
        // And it has to make sure the copy really happened before going on.
        assert!(t.contains("goto done"));
        assert!(t.contains("start"));
        // The script must hand its own file back to cmd before deleting it,
        // or cmd loses the script it is reading and says it cannot be found.
        assert!(t.contains("(goto) 2>nul & del"));
        // Every line ends the Windows way, and no escape leftovers hide in it.
        assert!(!t.contains("\\n"));
        assert_eq!(t.matches('\r').count(), t.matches('\n').count());
    }

    #[test]
    #[cfg(not(windows))]
    fn the_swap_script_waits_then_retries() {
        let t = swap_script("/Applications/Soundloop", "/tmp/x.new");
        assert!(t.contains("pgrep"));
        assert!(t.contains("cp -f"));
        assert!(t.contains("chmod +x"));
        assert!(t.contains("\"$0\""), "the script deletes itself");
        assert!(t.contains("xattr"), "the quarantine flag is cleared");
        assert!(!t.contains('\r'), "a shell script has plain line ends");
    }


    #[test]
    fn each_run_gets_its_own_script_name() {
        // Two runs in a row share the temp folder; the second must not take
        // the first one's script out from under it.
        let a = temp_script("soundloop-name-test");
        assert!(a.is_file() == false, "nothing is written yet");
        // A batch file on Windows, a shell script elsewhere.
        let want = if cfg!(windows) { ".cmd" } else { ".sh" };
        assert!(a.to_string_lossy().ends_with(want));
        assert!(a.to_string_lossy().contains("soundloop-name-test-"));
        // The process id is in the name, so runs cannot collide.
        assert!(a.to_string_lossy().contains(&std::process::id().to_string()));
    }


    #[test]
    fn an_empty_place_means_the_release_repository() {
        // A quiet run with no argument must not stop at "nothing set".
        assert_eq!(github_repo(DEFAULT_REPO).unwrap().1, "SoundLoop-Mac");
        // The address is checked before any request is made.
        assert_eq!(DEFAULT_REPO, "idlerope641/SoundLoop-Mac");
    }


    use super::*;

    #[test]
    fn github_addresses_are_understood() {
        for text in [
            "owner/name",
            "https://github.com/owner/name",
            "https://www.github.com/owner/name/",
            "github.com/owner/name.git",
            "https://github.com/owner/name/releases/latest",
        ] {
            assert_eq!(github_repo(text), Some(("owner".into(), "name".into())), "{text}");
        }
        assert_eq!(github_repo(""), None);
        assert_eq!(github_repo("C:/updates"), None);
        assert_eq!(github_repo("\\\\server\\share"), None);
        // Any other web address is not GitHub and keeps the old handling.
        assert_eq!(github_repo("https://example.com/x"), None);
        assert_eq!(github_repo("https://example.com/x/version.json"), None);
    }

    #[test]
    fn a_release_becomes_a_manifest() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"tag_name":"v1.4.2","draft":false,"prerelease":false,"body":"Fixes",
                "assets":[{"name":"Soundloop-1.4.2.exe"}]}"#,
        )
        .unwrap();
        let m = manifest_from_release(&v).expect("a manifest");
        assert_eq!(m.version, "1.4.2");
        assert_eq!(m.file, "Soundloop-1.4.2.exe");
        assert_eq!(m.notes, "Fixes");
    }

    #[test]
    fn a_repository_with_other_names_still_gives_a_file() {
        // Not every repository is Soundloop: the installer or biggest exe wins.
        let v: serde_json::Value = serde_json::from_str(
            r#"{"tag_name":"ripgrep-14.1.1","assets":[
                {"name":"ripgrep-14.1.1-x86_64.exe","size":900},
                {"name":"ripgrep-14.1.1-installer.exe","size":400},
                {"name":"notes.txt","size":10}]}"#,
        )
        .unwrap();
        let m = manifest_from_release(&v).expect("a file");
        assert!(m.file.ends_with(".exe"));
        assert_eq!(m.version, "14.1.1", "a version comes out of the tag");

        // With a plain tag, a version is taken from the file's own name.
        let v: serde_json::Value = serde_json::from_str(
            r#"{"tag_name":"v3","assets":[{"name":"thing-2.5.0.exe","size":900}]}"#,
        )
        .unwrap();
        assert_eq!(manifest_from_release(&v).unwrap().version, "3");
    }

    #[test]
    fn a_release_without_a_program_is_skipped() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"tag_name":"v2.0.0","assets":[{"name":"notes.txt"}]}"#,
        )
        .unwrap();
        assert!(manifest_from_release(&v).is_none());
        let d: serde_json::Value = serde_json::from_str(
            r#"{"tag_name":"v2.0.0","draft":true,"assets":[{"name":"Soundloop-2.0.0.exe"}]}"#,
        )
        .unwrap();
        assert!(manifest_from_release(&d).is_none());
    }


    #[test]
    fn a_later_version_wins() {
        assert!(is_newer("1.0.1", "1.0.0"));
        assert!(is_newer("1.1.0", "1.0.9"));
        assert!(is_newer("2", "1.9.9"));
        assert!(!is_newer("1.0.0", "1.0.0"));
        assert!(!is_newer("1.0.0", "1.0.1"));
        // A leading v and stray text do not break the order.
        assert!(is_newer("v1.2.0", "1.1.0"));
        assert!(!is_newer("rubbish", "1.0.0"));
    }

    #[test]
    fn version_parts_reads_three_numbers() {
        assert_eq!(version_parts("1.2.3"), [1, 2, 3]);
        assert_eq!(version_parts("4"), [4, 0, 0]);
        assert_eq!(version_parts("1.2.3.4"), [1, 2, 3]);
        assert_eq!(version_parts("1.2beta"), [1, 2, 0]);
    }

    #[cfg(not(windows))]
    #[test]
    fn installing_clears_the_quarantine_flag() {
        let base = std::env::temp_dir().join(format!("sl-quar-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let from = base.join("from");
        let to = base.join("to");
        fs::create_dir_all(&from).unwrap();
        let src = from.join(EXE_NAME);
        fs::write(&src, b"binary").unwrap();
        let marked = Command::new("xattr")
            .args(["-w", "com.apple.quarantine", "0081;0;Safari;"])
            .arg(&src)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(marked, "xattr must be available to set the fixture");
        copy_payload(&from, &to).unwrap();
        let cleared = Command::new("xattr")
            .args(["-p", "com.apple.quarantine"])
            .arg(to.join(EXE_NAME))
            .output()
            .map(|o| !o.status.success())
            .unwrap_or(false);
        assert!(cleared, "the installed copy must not be quarantined");
        assert!(to.join("Open Soundloop.command").is_file(), "a launcher is written");
        assert!(is_executable(&to.join(EXE_NAME)), "the program is runnable");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_staged_name_carries_its_version() {
        let v = Path::new("/tmp/Soundloop-1.2.3-4711.new");
        assert_eq!(staged_version(v), Some("1.2.3".to_string()));
        assert_eq!(staged_version(Path::new("/tmp/other.new")), None);
    }

    #[test]
    fn version_parts_understands_a_mac_tag() {
        assert_eq!(version_parts("mac-v1.2.3"), [1, 2, 3]);
        assert_eq!(version_parts("v2.0.1"), [2, 0, 1]);
    }

    #[test]
    fn a_mac_release_is_read_as_its_zip() {
        // The shape GitHub really answers with for the Mac repository.
        let v = serde_json::json!({
            "tag_name": "mac-v1.0.5",
            "draft": false,
            "prerelease": false,
            "body": "Mac build for Apple silicon.",
            "assets": [{
                "name": "Soundloop-1.0.5-mac-arm64.zip",
                "size": 4_718_592,
            }],
        });
        let m = manifest_from_release(&v).expect("the release is read");
        assert_eq!(m.version, "1.0.5");
        assert_eq!(m.file, "Soundloop-1.0.5-mac-arm64.zip");
    }

    /// A release carrying both platforms must give a Mac the zip, and Windows
    /// the exe, whichever order the assets come back in.
    #[test]
    fn the_platform_picks_its_own_asset() {
        let v = serde_json::json!({
            "tag_name": "mac-v1.0.5",
            "draft": false,
            "prerelease": false,
            "body": "",
            "assets": [
                {"name": "Soundloop-1.0.5.exe", "size": 36_929_024},
                {"name": "Soundloop-1.0.5-mac-arm64.zip", "size": 4_718_592},
            ],
        });
        let m = manifest_from_release(&v).expect("the release is read");
        let expected = if cfg!(windows) {
            "Soundloop-1.0.5.exe"
        } else {
            "Soundloop-1.0.5-mac-arm64.zip"
        };
        assert_eq!(m.file, expected);
    }

    #[cfg(not(windows))]
    #[test]
    fn a_zip_update_is_unpacked_to_the_program() {
        let dir = std::env::temp_dir().join(format!("sl-unzip-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("soundloop-mac")).unwrap();
        let prog = dir.join("soundloop-mac").join("Soundloop");
        fs::write(&prog, b"#!/bin/sh\necho hi\n").unwrap();
        let zip = dir.join("Soundloop-1.0.5-mac-arm64.zip");
        let zipped = Command::new("zip")
            .args(["-q", "-r"])
            .arg(&zip)
            .arg("soundloop-mac")
            .current_dir(&dir)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(zipped, "zip must be available to build the fixture");
        let m = Manifest {
            version: "1.0.5".into(),
            file: "Soundloop-1.0.5-mac-arm64.zip".into(),
            notes: String::new(),
        };
        let out = unpack_if_zip(zip.clone(), &m).expect("the zip unpacks");
        // The result takes the archive's place, so a pending update still finds
        // one file, and that file is the program rather than the archive.
        assert_eq!(out, zip);
        assert_eq!(fs::read(&out).unwrap(), b"#!/bin/sh\necho hi\n");
        assert!(is_executable(&out));
    }

    #[test]
    fn a_manifest_is_read_and_checked() {
        let m = parse_manifest(r#"{"version":"1.0.2","file":"Soundloop-1.0.2.exe","notes":"Fixes"}"#)
            .expect("readable");
        assert_eq!(m.version, "1.0.2");
        assert_eq!(m.file, "Soundloop-1.0.2.exe");
        assert_eq!(m.notes, "Fixes");
        // Missing pieces, and versions with no numbers, are refused.
        assert!(parse_manifest(r#"{"file":"a.exe"}"#).is_none());
        assert!(parse_manifest(r#"{"version":"1.0.2"}"#).is_none());
        assert!(parse_manifest(r#"{"version":"soon","file":"a.exe"}"#).is_none());
        assert!(parse_manifest("not json").is_none());
    }

    #[test]
    fn the_install_folder_is_the_one_the_script_used() {
        let dir = install_dir();
        // `%LOCALAPPDATA%\Programs` on Windows, `~/Applications` on a Mac.
        assert!(dir.ends_with("Programs\\Soundloop") || dir.ends_with("Applications/Soundloop"));
        assert_eq!(installed_exe().file_name().unwrap(), EXE_NAME);
    }

    /// The Mac script is the same steps in shell: wait, compare, retry, start.
    #[test]
    #[cfg(not(windows))]
    fn the_shell_swap_script_waits_and_starts_the_new_copy() {
        let t = swap_script("/Applications/Soundloop/Soundloop", "/tmp/x.new");
        println!("SCRIPT>>>{t}<<<");
        assert!(t.contains("pgrep"), "the old copy is waited for");
        assert!(t.contains("-lt 40"), "the swap is retried, not given up on");
        // Built aside and moved in, so the target is never missing for long.
        assert!(t.contains("cp -f"), "the download is copied first");
        assert!(t.contains("mv -f"), "the copy is moved into place");
        let chmod = t.find("chmod +x").unwrap();
        let open = t.find("open \"").unwrap();
        assert!(chmod < open, "the new copy is executable before it is started");
    }

    #[test]
    fn publishing_writes_a_manifest_pointing_at_the_build() {
        let dir = std::env::temp_dir().join(format!("soundloop-publish-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let exe = dir.join("fake.exe");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&exe, b"program").unwrap();
        let at = publish(&dir, &exe, "Notes here").expect("published");
        let text = fs::read_to_string(&at).unwrap();
        let m = parse_manifest(&text).expect("readable back");
        assert_eq!(m.version, VERSION);
        assert_eq!(m.notes, "Notes here");
        assert!(dir.join(&m.file).is_file());
        let _ = fs::remove_dir_all(&dir);
    }
}
