//! Soundloop Setup: installs Soundloop, pushes updates out to people who have
//! it, and pulls an update in.
//!
//! One window with four screens. Someone who is sent the file only ever sees
//! Install; the update tools appear once the program is installed.

#![windows_subsystem = "windows"]

#[path = "update.rs"]
mod update;

use eframe::egui::*;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

const VERSION: &str = update::VERSION;

/// What the window is showing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Install,
    Publish,
    Get,
    Remove,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Kind {
    #[default]
    Info,
    Good,
    Bad,
}

struct Setup {
    screen: Screen,
    /// The folder this file was started from; the payload sits beside it.
    here: PathBuf,
    folder: PathBuf,
    shortcut: bool,
    busy: bool,
    log: Vec<(Kind, String)>,
    /// A remote or folder people update from.
    from: String,
    notes: String,
    /// The published version the person was told about, so a push can be
    /// confirmed against a real read-back.
    pushed: Option<update::Manifest>,
    done: bool,
}

impl Default for Setup {
    fn default() -> Self {
        let here = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        Setup {
            screen: Screen::Install,
            here,
            folder: update::install_dir(),
            shortcut: true,
            busy: false,
            log: Vec::new(),
            // The release repository is the usual place to push to.
            from: String::from("idlerope641/SoundLoop-Mac"),
            notes: String::new(),
            pushed: None,
            done: false,
        }
    }
}

impl Setup {
    fn say(&mut self, kind: Kind, text: impl Into<String>) {
        self.log.push((kind, text.into()));
    }

    /// Picks up a finished job from the worker thread.
    fn tick(&mut self) {
        if !DONE.swap(false, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        self.busy = false;
        self.done = true;
        if let Some(m) = PUBLISHED.lock().unwrap().take() {
            let (version, notes) = (m.version.clone(), m.notes.clone());
            self.pushed = Some(m);
            self.say(Kind::Good, format!("Version {version} is published."));
            if !notes.is_empty() {
                self.say(Kind::Info, notes);
            }
        }
        if let Some(file) = APPLIED.lock().unwrap().take() {
            self.say(
                Kind::Good,
                format!("The update is in place. Soundloop starts again on its own ({}).", file.display()),
            );
        }
        match RESULT.lock().unwrap().clone() {
            Ok(()) => self.say(Kind::Good, "Done."),
            Err(e) => self.say(Kind::Bad, e),
        }
        *RESULT.lock().unwrap() = Ok(());
    }
}

fn main() -> eframe::Result {
    let mut args = std::env::args().skip(1);
    let first = args.next().unwrap_or_default();
    let mut app = Setup::default();
    match first.as_str() {
        "--uninstall" => {
            // Removing is quick and needs no window.
            match update::uninstall() {
                Ok(()) => {
                    note_window("Soundloop has been removed.", "Your converted songs are still there.");
                }
                Err(e) => note_window("Soundloop could not be fully removed.", &e),
            }
            return Ok(());
        }
        // Quiet download, to prove the file itself arrives and adds up:
        //   SoundloopSetup.exe --download <place>
        "--download" => {
            let base = update::place(&args.next().unwrap_or_default()).to_string();
            let res = update::fetch_manifest(&base).and_then(|m| {
                let (path, size) = update::fetch_file(&base, &m)?;
                update::check_public(&path, &m)?;
                Ok(format!(
                    "downloaded {} ({} bytes, version {}) to {}",
                    m.file,
                    size,
                    m.version,
                    path.display()
                ))
            });
            report(res);
            return Ok(());
        }
        // Quiet look at a place for updates, so the answer can be read without a
        // window: it says the version it found, or why it found none.
        "--check" => {
            let base = update::place(&args.next().unwrap_or_default()).to_string();
            let res = update::fetch_manifest(&base).map(|m| {
                format!(
                    "{} offers version {} ({})",
                    base,
                    m.version,
                    if m.notes.is_empty() {
                        "no notes"
                    } else {
                        "with notes"
                    }
                )
            });
            report(res.clone());
            if let Err(e) = res {
                note_window("The update address could not be read.", &e);
            }
            return Ok(());
        }
        // Quiet install, for a script or a test. The answer goes in a file,
        // since a windowed program has nowhere to print it.
        "--install" => {
            let here = app.here.clone();
            update::kill_running();
            let res = update::copy_payload(&here, &update::install_dir())
                .and_then(|_| update::make_shortcuts());
            report(res.map(|_| format!("installed to {}", update::install_dir().display())));
            return Ok(());
        }
        // Quiet publish, for a script or a test. A folder writes version.json;
        // an owner/name (or GitHub link) publishes a release instead:
        //   SoundloopSetup.exe --publish <folder|owner/name> [notes]
        "--publish" => {
            let where_to = args.next().unwrap_or_default();
            let notes: String = args.next().unwrap_or_default();
            let dir = PathBuf::from(&where_to);
    let src = [
        update::EXE_NAME.to_string(),
        format!("target/release/{}", update::EXE_NAME),
        format!("target/debug/{}", update::EXE_NAME),
        "target/release/Soundloop".to_string(),
        "target/debug/Soundloop".to_string(),
    ]
    .iter()
    .map(|rel| app.here.join(rel))
    .find(|p| p.is_file());

            // Each branch says what it did, so nothing is read back afterwards
            // (report writes the "ok " prefix a check looks for).
            let out = match src {
                Some(src) if update::github_repo(&where_to).is_some() => {
                    update::publish_github(&where_to, &src, &notes)
                        .map(|what| format!("published {what}"))
                }
                Some(src) => update::publish(&dir, &src, &notes).and_then(|_| {
                    update::fetch_manifest(&dir.display().to_string())
                        .map(|m| format!("published {} there", m.version))
                }),
                None => Err("There is no built program to publish.".to_string()),
            };
            let failed = out.is_err();
            report(out);
            if failed {
                std::process::exit(1);
            }
            return Ok(());
        }
        // Same work as the install button, without the window:
        //   SoundloopSetup --install
        "--install" => {
            let here = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                .unwrap_or_default();
            let res = update::copy_payload(&here, &update::install_dir());
            report(res.map(|_| format!("installed to {}", update::install_dir().display())));
            return Ok(());
        }
        "--update" => {
            app.screen = Screen::Get;
            app.from = args.next().unwrap_or_default();
        }
        "--apply-update" => {
            let file = update::pending_update();
            match file {
                Some(f) if update::is_installed() => {
                    let res = update::apply(&f);
                    report(res.map(|_| "update started".to_string()));
                    return Ok(());
                }
                Some(_) => report(Err("Soundloop is not installed for this user.".into())),
                None => report(Err("The downloaded file is no longer there.".into())),
            }
            return Ok(());
        }
        _ => {}
    }
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([620., 560.])
            .with_min_inner_size([560., 500.])
            .with_title("Soundloop Setup"),
        ..Default::default()
    };
    eframe::run_native("Soundloop Setup", options, Box::new(|cc| {
        install_look(&cc.egui_ctx);
        Ok(Box::new(app))
    }))
}

/// Leaves the answer of a quiet run where a script can read it.
fn report(res: Result<String, String>) {
    let text = match res {
        Ok(what) => format!("ok {what}"),
        Err(e) => format!("failed {e}"),
    };
    let _ = std::fs::write(std::env::temp_dir().join("soundloop-result.txt"), text);
}

/// A short message on its own, for the paths that run without a window.
fn note_window(title: &str, body: &str) {
    let _ = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!(
                "Add-Type -AssemblyName PresentationFramework; [System.Windows.MessageBox]::Show('{}','{}') > $null",
                body.replace('\'', "''"),
                title.replace('\'', "''")
            ),
        ])
        .status();
}

fn install_look(ctx: &Context) {
    let mut s = (*ctx.style()).clone();
    s.spacing.item_spacing = vec2(8., 8.);
    s.visuals = Visuals::light();
    s.visuals.panel_fill = Color32::from_rgb(243, 246, 250);
    s.visuals.window_fill = Color32::WHITE;
    s.text_styles
        .insert(TextStyle::Body, FontId::proportional(14.5));
    ctx.set_style(s);
}

const INK: Color32 = Color32::from_rgb(27, 32, 42);
const GRAY: Color32 = Color32::from_rgb(101, 111, 128);
const ACCENT: Color32 = Color32::from_rgb(43, 106, 220);
const BORDER: Color32 = Color32::from_rgb(214, 220, 229);
const GOOD: Color32 = Color32::from_rgb(24, 145, 105);
const BAD: Color32 = Color32::from_rgb(199, 58, 74);

impl eframe::App for Setup {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(120));
        self.tick();
        CentralPanel::default().show(ctx, |ui| {
            self.head(ui);
            match self.screen {
                Screen::Install => self.install_tab(ui),
                Screen::Publish => self.publish_tab(ui),
                Screen::Get => self.get_tab(ui),
                Screen::Remove => self.remove_tab(ui),
            }
            ui.add_space(10.);
            self.log_area(ui);
        });
    }
}

fn card(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(Color32::WHITE)
        .stroke(Stroke::new(1_f32, BORDER))
        .corner_radius(10)
        .inner_margin(16)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
}

impl Setup {
    fn head(&mut self, ui: &mut Ui) {
        ui.add_space(6.);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Soundloop").size(21.).strong().color(INK));
            ui.label(RichText::new("Setup").size(21.).color(GRAY));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("version {VERSION}")).size(12.).color(GRAY));
            });
        });
        ui.label(
            RichText::new(
                "Installs the program and keeps it up to date. Everything stays in your own user folder, and no administrator is needed.",
            )
            .size(12.5)
            .color(GRAY),
        );
        ui.add_space(4.);
        ui.horizontal(|ui| {
            for (s, label) in [
                (Screen::Install, "Install"),
                (Screen::Publish, "Push an update"),
                (Screen::Get, "Get an update"),
                (Screen::Remove, "Remove"),
            ] {
                let on = self.screen == s;
                let text = RichText::new(label)
                    .size(13.5)
                    .color(if on { ACCENT } else { GRAY });
                if ui
                    .add(Button::new(text).frame(false).min_size(vec2(0., 26.)))
                    .clicked()
                {
                    self.screen = s;
                    self.log.clear();
                }
            }
        });
        ui.painter().hline(
            ui.min_rect().x_range(),
            ui.cursor().top(),
            Stroke::new(1_f32, BORDER),
        );
        ui.add_space(6.);
    }

    fn log_area(&mut self, ui: &mut Ui) {
        if self.log.is_empty() {
            return;
        }
        ScrollArea::vertical()
            .id_salt("log")
            .max_height(150.)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (kind, line) in &self.log {
                    let col = match kind {
                        Kind::Info => GRAY,
                        Kind::Good => GOOD,
                        Kind::Bad => BAD,
                    };
                    ui.label(RichText::new(line).size(12.5).color(col));
                }
            });
    }

    fn install_tab(&mut self, ui: &mut Ui) {
        let installed = update::is_installed();
        let existing = update::installed_version();
        let payload = self.here.join(update::EXE_NAME);
        let ready = payload.is_file();
        let missing: Vec<&str> = update::HELPERS
            .iter()
            .copied()
            .filter(|h| !self.here.join(h).is_file())
            .collect();
        let mut go = false;
        let mut open = false;

        card(ui, |ui| {
            if !ready {
                ui.label(
                    RichText::new("The program file is missing.")
                        .size(15.)
                        .strong()
                        .color(BAD),
                );
                ui.label(
                    RichText::new(format!(
                        "Soundloop Setup needs {} beside it. Keep the whole unpacked folder together.",
                        update::EXE_NAME
                    ))
                    .size(12.5)
                    .color(GRAY),
                );
            } else if installed {
                ui.label(RichText::new("Soundloop is already installed").size(15.).strong().color(INK));
                ui.label(
                    RichText::new(format!(
                        "Version {} is in {}. Installing this file ({VERSION}) replaces it and keeps your settings and songs.",
                        existing.unwrap_or_else(|| "an older".into()),
                        update::install_dir().display()
                    ))
                    .size(12.5)
                    .color(GRAY),
                );
            } else {
                ui.label(RichText::new("Install Soundloop on this PC").size(15.).strong().color(INK));
                ui.label(
                    RichText::new(
                        "The program, its three helper programs and a shortcut are copied into your own folder. Your converted songs go wherever you set inside the program.",
                    )
                    .size(12.5)
                    .color(GRAY),
                );
            }
            if !missing.is_empty() {
                ui.add_space(4.);
                ui.label(
                    RichText::new(format!("Still needed beside this file: {}", missing.join(", ")))
                        .size(12.5)
                        .color(BAD),
                );
            }
            ui.add_space(10.);
            ui.label(RichText::new("Install into").size(12.5).color(GRAY));
            ui.label(RichText::new(self.folder.display().to_string()).size(13.).color(INK));
            ui.add_space(8.);
            ui.checkbox(&mut self.shortcut, "Add a Start Menu shortcut and a Desktop shortcut");
            ui.add_space(12.);
            ui.horizontal(|ui| {
                let go_label = if installed { "Update this PC" } else { "Install" };
                if ui
                    .add_enabled(
                        ready && !self.busy,
                        Button::new(RichText::new(go_label).size(14.).color(Color32::WHITE))
                            .fill(ACCENT)
                            .min_size(vec2(150., 34.)),
                    )
                    .clicked()
                {
                    go = true;
                }
                if update::is_installed() && ui.button("Open Soundloop").clicked() {
                    open = true;
                }
            });
        });

        if open {
            let _ = std::process::Command::new(update::installed_exe()).spawn();
        }
        if go {
            let here = self.here.clone();
            let payload = payload.clone();
            let folder = self.folder.clone();
            let shortcut = self.shortcut;
            self.busy = true;
            self.log.clear();
            self.say(Kind::Info, "Copying the program into place…");
            std::thread::spawn(move || {
                update::kill_running();
                let res = update::copy_payload(&here, &folder).and_then(|_| {
                    if shortcut {
                        update::make_shortcuts()?
                    }
                    Ok(())
                });
                let _ = payload;
                *RESULT.lock().unwrap() = res;
                DONE.store(true, std::sync::atomic::Ordering::SeqCst);
            });
        }
    }

    fn publish_tab(&mut self, ui: &mut Ui) {
        let mut go = false;
        let mut gh = false;
        let mut browse = false;
        let mut copy = false;
        card(ui, |ui| {
            ui.label(RichText::new("Push this build out").size(15.).strong().color(INK));
            ui.label(
                RichText::new(
                    "Copies this build, under its version number, into a folder you share. A GitHub link (owner/name) publishes a release instead, which is the simplest thing to keep online: nothing has to be hosted by you.",
                )
                .size(12.5)
                .color(GRAY),
            );
            ui.add_space(10.);
            ui.label(RichText::new("Share folder, web address or GitHub repository").size(12.5).color(GRAY));
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.from)
                        .hint_text("\\\\server\\share\\soundloop, https://… or owner/name")
                        .desired_width(340.),
                );
                if ui.button("Choose folder…").clicked() {
                    browse = true;
                }
            });
            ui.add_space(8.);
            ui.label(RichText::new("What changed (shown to them)").size(12.5).color(GRAY));
            ui.add(
                TextEdit::singleline(&mut self.notes)
                    .hint_text("Fixed the queue scrolling")
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(12.);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !self.busy && !self.from.trim().is_empty(),
                        Button::new(RichText::new("Push").size(14.).color(Color32::WHITE))
                            .fill(ACCENT)
                            .min_size(vec2(120., 34.)),
                    )
                    .clicked()
                {
                    go = true;
                }
                let build = self.build_exe();
                if ui
                    .add_enabled(build.is_some(), Button::new("Use the build in this folder"))
                    .clicked()
                {
                    copy = true;
                }
                if ui
                    .add_enabled(
                        !self.busy && update::github_repo(self.from.trim()).is_some(),
                        Button::new("Push as a GitHub release"),
                    )
                    .on_hover_text(
                        "Needs a token: run `gh auth token` and set it as SOUNDLOOP_GITHUB_TOKEN.",
                    )
                    .clicked()
                {
                    gh = true;
                }
            });
            if update::github_repo(self.from.trim()).is_some() {
                ui.label(
                    RichText::new(if update::github_token().is_some() {
                        "A GitHub token was found; the release can be published from here."
                    } else {
                        "No GitHub token found: set SOUNDLOOP_GITHUB_TOKEN to publish from here."
                    })
                    .size(12.)
                    .color(if update::github_token().is_some() { GRAY } else { BAD }),
                );
            }
            ui.add_space(6.);
            match self.build_exe() {
                Some(p) => ui.label(
                    RichText::new(format!("Build found: {}", p.display())).size(12.).color(GRAY),
                ),
                None => ui.label(
                    RichText::new("No built program found here; put Soundloop.exe beside this file.")
                        .size(12.)
                        .color(GRAY),
                ),
            };
        });

        if browse {
            if let Some(dir) = rfd_pick("Choose where the update should be published") {
                self.from = dir.display().to_string();
            }
        }
        if copy {
            self.say(
                Kind::Info,
                format!("{} is the file that will be published.", update::EXE_NAME),
            );
        }
        if gh {
            let repo = self.from.trim().to_string();
            let notes = self.notes.trim().to_string();
            match self.build_exe() {
                Some(src) => {
                    self.busy = true;
                    self.log.clear();
                    self.say(Kind::Info, "Publishing the release…");
                    std::thread::spawn(move || {
                        let res = update::publish_github(&repo, &src, &notes).map(|what| {
                            update::Manifest {
                            version: VERSION.to_string(),
                            file: String::new(),
                            notes: what,
                        }
                        });
                        match res {
                            Ok(m) => {
                                *PUBLISHED.lock().unwrap() = Some(m);
                                *RESULT.lock().unwrap() = Ok(());
                            }
                            Err(e) => *RESULT.lock().unwrap() = Err(e),
                        }
                        DONE.store(true, std::sync::atomic::Ordering::SeqCst);
                    });
                }
                None => self.say(Kind::Bad, "There is no built program to publish."),
            }
        }
        if go {
            let dir = PathBuf::from(self.from.trim());
            let src = self.build_exe().or_else(|| Some(self.here.join(update::EXE_NAME))).filter(|p| p.is_file());
            let notes = self.notes.trim().to_string();
            match src {
                Some(src) => {
                    self.busy = true;
                    self.log.clear();
                    self.say(Kind::Info, "Publishing…");
                    // Reading it straight back proves the folder works.
                    let dir2 = dir.clone();
                    std::thread::spawn(move || {
                        let res = update::publish(&dir2, &src, &notes).and_then(|_| {
                            let m = update::fetch_manifest(&dir2.display().to_string())?;
                            if !update::is_newer(&m.version, VERSION)
                                && update::version_parts(&m.version) != update::version_parts(VERSION)
                            {
                                return Err(format!(
                                    "The folder is already at {}, which is later than this build ({VERSION}). Raise the version in Cargo.toml first.",
                                    m.version
                                ));
                            }
                            Ok(m)
                        });
                        match res {
                            Ok(m) => {
                                *PUBLISHED.lock().unwrap() = Some(m);
                                *RESULT.lock().unwrap() = Ok(());
                            }
                            Err(e) => {
                                *RESULT.lock().unwrap() = Err(e);
                            }
                        }
                        DONE.store(true, std::sync::atomic::Ordering::SeqCst);
                    });
                }
                None => self.say(Kind::Bad, "There is no built program to publish."),
            }
        }
    }

    fn build_exe(&self) -> Option<PathBuf> {
        for rel in [
            update::EXE_NAME,
            "target/release/Soundloop",
            "target/debug/Soundloop",
        ] {
            let p = self.here.join(rel);
            if p.is_file() {
                return Some(p);
            }
        }
        None
    }

    fn get_tab(&mut self, ui: &mut Ui) {
        let mut check = false;
        let mut apply = false;

        let installed = update::installed_version().unwrap_or_else(|| "not installed".into());
        card(ui, |ui| {
            ui.label(RichText::new("Get an update from a folder or address").size(15.).strong().color(INK));
            ui.label(
                RichText::new(format!("This PC has version {installed}."))
                    .size(12.5)
                    .color(GRAY),
            );
            ui.add_space(8.);
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.from)
                        .hint_text("\\\\server\\share\\soundloop or https://…")
                        .desired_width(380.),
                );
                if ui
                    .add_enabled(!self.busy && !self.from.trim().is_empty(), Button::new("Check"))
                    .clicked()
                {
                    check = true;
                }
            });
            if let Some(m) = &self.pushed {
                ui.add_space(8.);
                ui.label(
                    RichText::new(format!("Version {} is there.", m.version))
                        .size(13.5)
                        .strong()
                        .color(GOOD),
                );
                if !m.notes.is_empty() {
                    ui.label(RichText::new(&m.notes).size(12.5).color(GRAY));
                }
                ui.add_space(8.);
                if ui
                    .add_enabled(
                        !self.busy && update::is_installed(),
                        Button::new(RichText::new("Install the update").size(14.).color(Color32::WHITE))
                            .fill(ACCENT)
                            .min_size(vec2(170., 34.)),
                    )
                    .clicked()
                {
                    apply = true;
                }
            }
        });
        if check {
            let base = self.from.trim().to_string();
            self.busy = true;
            self.log.clear();
            self.say(Kind::Info, "Looking…");
            std::thread::spawn(move || {
                let now = update::installed_version().unwrap_or_else(|| VERSION.into());
                let res = update::fetch_manifest(&base).and_then(|m| {
                    if update::is_newer(&m.version, &now) || update::version_parts(&m.version) != update::version_parts(&now) && m.version == VERSION {
                        Ok(m)
                    } else {
                        Err(format!("Version {} is there, and this PC already has {now}.", m.version))
                    }
                });
                match res {
                    Ok(m) => {
                        *PUBLISHED.lock().unwrap() = Some(m);
                        *RESULT.lock().unwrap() = Ok(());
                    }
                    Err(e) => {
                        *RESULT.lock().unwrap() = Err(e);
                    }
                }
                DONE.store(true, std::sync::atomic::Ordering::SeqCst);
            });
        }
        if apply {
            if let Some(m) = self.pushed.clone() {
                let base = self.from.trim().to_string();
                self.busy = true;
                self.log.clear();
                self.say(Kind::Info, "Downloading the update…");
                std::thread::spawn(move || {
                    let res = update::stage(&base, &m)
                        .and_then(|file| {
                            update::check_public(&file, &m)?;
                            update::kill_running();
                            update::apply(&file).map(|_| file)
                        });
                    match res {
                        Ok(file) => {
                            *RESULT.lock().unwrap() = Ok(());
                            *APPLIED.lock().unwrap() = Some(file);
                        }
                        Err(e) => {
                            *RESULT.lock().unwrap() = Err(e);
                        }
                    }
                    DONE.store(true, std::sync::atomic::Ordering::SeqCst);
                });
            }
        }
    }

    fn remove_tab(&mut self, ui: &mut Ui) {
        let installed = update::is_installed();
        let mut go = false;
        card(ui, |ui| {
            ui.label(RichText::new("Remove Soundloop from this PC").size(15.).strong().color(INK));
            ui.label(
                RichText::new(
                    "The program, its helpers, the shortcuts and the Settings > Apps entry are removed. Your converted songs and saved settings stay where they are.",
                )
                .size(12.5)
                .color(GRAY),
            );
            ui.add_space(12.);
            if installed {
                if ui
                    .add_enabled(!self.busy, Button::new("Remove").min_size(vec2(120., 32.)))
                    .clicked()
                {
                    go = true;
                }
            } else {
                ui.label(RichText::new("Nothing is installed for this user.").size(12.5).color(GRAY));
            }
        });
        if go {
            self.busy = true;
            self.log.clear();
            std::thread::spawn(|| {
                let res = update::uninstall();
                *RESULT.lock().unwrap() = res;
                DONE.store(true, std::sync::atomic::Ordering::SeqCst);
            });
        }
    }
}

static RESULT: std::sync::Mutex<Result<(), String>> = std::sync::Mutex::new(Ok(()));
static PUBLISHED: std::sync::Mutex<Option<update::Manifest>> = std::sync::Mutex::new(None);
static APPLIED: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A plain folder picker, through the same Windows dialog the main program
/// uses.
fn rfd_pick(title: &str) -> Option<PathBuf> {
    let out = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-STA",
            "-Command",
            &format!(
                "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.FolderBrowserDialog; $d.Description = '{}'; if ($d.ShowDialog() -eq 'OK') {{ $d.SelectedPath }}",
                title
            ),
        ])
        .output()
        .ok()?;
    let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if p.is_empty() {
        None
    } else {
        Some(PathBuf::from(p))
    }
}
