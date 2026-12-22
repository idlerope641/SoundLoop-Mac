//! Build step: provides the linker shim and gives the Windows program its
//! name, description, version and icon.
//!
//! There is no resource compiler on the build machine and the toolchain has
//! no assembler, so the resource object is written here byte by byte: one
//! read-only section holding an icon, an icon group and a `VERSIONINFO` block.
//! The linker turns that section into the program's resource directory, and a
//! dummy symbol in the same object keeps the section from being discarded.
//!
//! Only a Windows build needs any of this. Other systems link with their own
//! linker and take the name and icon from the app bundle, so this step stops
//! early there. That leaves the Windows-only helpers below unused on a Mac,
//! hence the `allow`.

#![allow(dead_code)]

mod png;

fn main() {
    let root = std::process::Command::new(std::env::var_os("RUSTC").unwrap())
        .args(["--print", "sysroot"])
        .output()
        .unwrap();
    let linker = format!(
        "{}/lib/rustlib/{}/bin/rust-lld.exe",
        String::from_utf8(root.stdout).unwrap().trim(),
        std::env::var("HOST").unwrap()
    );
    let out = std::env::var("OUT_DIR").unwrap();
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=logo.png");
    println!("cargo:rerun-if-changed=linker.rs");
    println!("cargo:rustc-link-arg=-B{out}/");

    // Only a Windows build needs any of the rest: the resource object, the
    // linker shim (it adds that object to the link line) and the window
    // subsystem icon. Every other system links with its own linker, so this
    // step is skipped there and `linker.rs` is not compiled at all.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        println!("cargo:rustc-cfg=windows_resources");
        return;
    }
    let (section, relocs) = resources();
    std::fs::write(format!("{out}/res.o"), object(&section, &relocs)).unwrap();
    let object = format!("{out}/res.o");
    let mut cmd = std::process::Command::new(std::env::var_os("RUSTC").unwrap());
    cmd.env("BUNDLED_LLD", &linker)
        .env("RES_OBJECT", &object)
        .args(["linker.rs", "-o", &format!("{out}/ld.exe")]);
    assert!(cmd.status().unwrap().success(), "the linker shim did not build");
}

/// The icon, at the sizes Windows asks for.
const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

const NAME: &str = "Soundloop";
const TITLE: &str = "Soundloop";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The name and title stamped in. The setup program gets its own, so the two
/// are told apart by Windows and by anyone looking at the file.
fn names() -> (&'static str, &'static str) {
    match option_env!("CARGO_BIN_NAME") {
        Some("Soundloop Setup") | Some("SoundloopSetup") => ("SoundloopSetup", "Soundloop Setup"),
        _ => (NAME, TITLE),
    }
}
const COPYRIGHT: &str = "Free to use.";

/// US English: the language resources are filed under.
const LANG: u32 = 0x0409;

/// Resource types: the pictures, the icon group that names them, and the
/// version stamp. All three by number: that is how Windows asks for them.
const TYPES: [u32; 3] = [3, 14, 16];

/// The infinity mark on a white tile, at `size`.
fn icon_image(size: u32) -> png::Image {
    let size = size.min(256);
    let crop = png::logo_crop();
    let mut canvas = png::Image::new(size, size);
    let room = size as f64 * 0.84;
    let scale = room / crop.w.max(crop.h).max(1) as f64;
    let nw = ((crop.w as f64 * scale).round() as u32).clamp(1, size);
    let nh = ((crop.h as f64 * scale).round() as u32).clamp(1, size);
    canvas.overlay(&crop.resize(nw, nh), (size - nw) / 2, (size - nh) / 2);
    canvas
}

fn resources() -> (Vec<u8>, Vec<usize>) {
    // Each blob belongs to one of the types, in the order of `TYPES`.
    let images: Vec<Vec<u8>> = SIZES.iter().map(|s| icon_image(*s).encode()).collect();
    let group = icon_group(&images);
    let version = version_block();
    let mut blobs: Vec<(usize, &[u8])> = Vec::new();
    for image in &images {
        blobs.push((0, image));
    }
    blobs.push((1, &group));
    blobs.push((2, &version));

    // A directory is 16 bytes plus 8 per entry, so sizes depend on the counts.
    let mut per_type = [0usize; TYPES.len()];
    for (slot, _) in &blobs {
        per_type[*slot] += 1;
    }
    const ROOT: usize = 16 + TYPES.len() * 8;
    const LANGDIR: usize = 16 + 8;
    const ENTRY: usize = 16;

    // Root directory, then per type its name directory and language
    // directories, then the data entries, then the blobs.
    let mut dir_of = Vec::new();
    let mut at = ROOT;
    for slot in 0..TYPES.len() {
        dir_of.push(at);
        at += 16 + per_type[slot] * 8 + per_type[slot] * LANGDIR;
    }
    let entry_base = at;
    let mut first = [0usize; TYPES.len()];
    let mut running = 0;
    for slot in 0..TYPES.len() {
        first[slot] = running;
        running += per_type[slot];
    }
    at += blobs.len() * ENTRY;
    let mut offsets = Vec::new();
    for (_, blob) in &blobs {
        at = (at + 3) & !3;
        offsets.push(at);
        at += blob.len();
    }
    let mut section = vec![0u8; (at + 3) & !3];

    // Root directory: the types, in ascending order.
    put(&mut section, 4, &0u32.to_le_bytes());
    put(&mut section, 12, &0u16.to_le_bytes());
    put(&mut section, 14, &(TYPES.len() as u16).to_le_bytes());

    for (slot, kind) in TYPES.into_iter().enumerate() {
        let here = dir_of[slot];
        put(&mut section, 16 + slot * 8, &kind.to_le_bytes());
        put(
            &mut section,
            16 + slot * 8 + 4,
            &(0x8000_0000 | here as u32).to_le_bytes(),
        );
        // A name per blob, numbered from one, each with one language.
        put(&mut section, here + 14, &(per_type[slot] as u16).to_le_bytes());
        let mut lang = here + 16 + per_type[slot] * 8;
        for name in 0..per_type[slot] {
            put(&mut section, here + 16 + name * 8, &((name + 1) as u32).to_le_bytes());
            put(
                &mut section,
                here + 20 + name * 8,
                &(0x8000_0000 | lang as u32).to_le_bytes(),
            );
            // One language, US English: the language the version stamp names
            // in its own translation list, so lookups line up.
            put(&mut section, lang + 14, &1u16.to_le_bytes());
            put(&mut section, lang + 16, &LANG.to_le_bytes());
            let entry = entry_base + (first[slot] + name) * ENTRY;
            put(
                &mut section,
                lang + 20,
                // No high bit here: that marks a directory, not a data entry.
                &(entry as u32).to_le_bytes(),
            );
            lang += LANGDIR;
        }
    }

    let mut entry_of_blob = vec![0usize; blobs.len()];
    let mut seen = [0usize; TYPES.len()];
    for (n, (slot, _)) in blobs.iter().enumerate() {
        entry_of_blob[n] = entry_base + (first[*slot] + seen[*slot]) * ENTRY;
        seen[*slot] += 1;
    }

    let mut relocs = Vec::new();
    for (n, (_, blob)) in blobs.iter().enumerate() {
        let entry = entry_of_blob[n];
        // The offset is an address, so it holds the section-relative offset
        // and a relocation adds the section's own address to it.
        put(&mut section, entry, &(offsets[n] as u32).to_le_bytes());
        relocs.push(entry);
        put(&mut section, entry + 4, &(blob.len() as u32).to_le_bytes());
        put(&mut section, offsets[n], blob);
    }
    (section, relocs)
}

fn put(into: &mut [u8], at: usize, bytes: &[u8]) {
    into[at..at + bytes.len()].copy_from_slice(bytes);
}

/// The icon group, which names the icon images by number.
fn icon_group(images: &[Vec<u8>]) -> Vec<u8> {
    let mut group = vec![0, 0, 1, 0];
    group.extend_from_slice(&(images.len() as u16).to_le_bytes());
    for (n, size) in SIZES.iter().enumerate() {
        let dim = if *size >= 256 { 0 } else { *size as u8 };
        group.extend_from_slice(&[dim, dim, 0, 0]);
        group.extend_from_slice(&1u16.to_le_bytes());
        group.extend_from_slice(&32u16.to_le_bytes());
        group.extend_from_slice(&(images[n].len() as u32).to_le_bytes());
        group.extend_from_slice(&(n as u16 + 1).to_le_bytes());
    }
    group
}

/// A COFF object file: one read-only section, the addresses in it that need
/// relocating, and the symbol that keeps the section alive.
fn object(section: &[u8], relocs: &[usize]) -> Vec<u8> {
    let mut o = Vec::new();
    let relocs_at = 20 + 40 + section.len();
    let symbols_at = relocs_at + relocs.len() * 10;
    const IMAGE_REL_AMD64_ADDR32NB: u16 = 0x0003;

    o.extend_from_slice(&0x8664u16.to_le_bytes());
    o.extend_from_slice(&1u16.to_le_bytes());
    o.extend_from_slice(&0u32.to_le_bytes());
    o.extend_from_slice(&(symbols_at as u32).to_le_bytes());
    o.extend_from_slice(&1u32.to_le_bytes());
    o.extend_from_slice(&0u16.to_le_bytes());
    o.extend_from_slice(&0u16.to_le_bytes());
    o.extend_from_slice(b".rsrc\0\0\0");
    o.extend_from_slice(&(section.len() as u32).to_le_bytes());
    o.extend_from_slice(&0u32.to_le_bytes());
    o.extend_from_slice(&(section.len() as u32).to_le_bytes());
    o.extend_from_slice(&60u32.to_le_bytes());
    o.extend_from_slice(&(relocs_at as u32).to_le_bytes());
    o.extend_from_slice(&0u32.to_le_bytes());
    o.extend_from_slice(&(relocs.len() as u16).to_le_bytes());
    o.extend_from_slice(&0u16.to_le_bytes());
    o.extend_from_slice(&0x4000_0040u32.to_le_bytes());
    o.extend_from_slice(section);

    for at in relocs {
        o.extend_from_slice(&(*at as u32).to_le_bytes());
        o.extend_from_slice(&0u32.to_le_bytes());
        o.extend_from_slice(&IMAGE_REL_AMD64_ADDR32NB.to_le_bytes());
    }

    // Symbol record, section 1, external. main.rs points at the symbol, which
    // is what stops the section being discarded as unused. Names longer than
    // eight bytes live in the string table, so the name field holds that
    // name's offset there instead.
    o.extend_from_slice(&[0, 0, 0, 0, 4, 0, 0, 0]);
    o.extend_from_slice(&0u32.to_le_bytes());
    o.extend_from_slice(&1i16.to_le_bytes());
    o.extend_from_slice(&0u16.to_le_bytes());
    o.push(2);
    o.push(0);
    o.extend_from_slice(&23u32.to_le_bytes());
    o.extend_from_slice(b"SoundloopResources\0");
    o
}

/// A UTF-16 string with its terminator.
fn wide(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for unit in text.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out.extend_from_slice(&[0, 0]);
    out
}

/// Pads to a four-byte boundary. The six-byte block header sits in front of
/// the body, so the count has to account for it.
fn pad4(bytes: &mut Vec<u8>) {
    while (bytes.len() + 6) % 4 != 0 {
        bytes.push(0);
    }
}

/// A version block: length, value length, kind, key, value, children.
fn block(key: &str, kind: u16, value: &[u8], value_len: u16, children: &[u8]) -> Vec<u8> {
    let mut body = wide(key);
    pad4(&mut body);
    body.extend_from_slice(value);
    pad4(&mut body);
    body.extend_from_slice(children);
    let mut out = Vec::new();
    out.extend_from_slice(&((6 + body.len()) as u16).to_le_bytes());
    out.extend_from_slice(&value_len.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&body);
    out
}

fn text_block(key: &str, value: &str) -> Vec<u8> {
    block(
        key,
        1,
        &wide(value),
        value.encode_utf16().count() as u16 + 1,
        &[],
    )
}

/// The version stamp Explorer and the search index read.
fn version_block() -> Vec<u8> {
    let mut strings = Vec::new();
    let (name, title) = names();
    for (key, value) in [
        ("CompanyName", name),
        ("FileDescription", title),
        ("FileVersion", VERSION),
        ("InternalName", name),
        ("LegalCopyright", COPYRIGHT),
        ("OriginalFilename", "Soundloop.exe"),
        ("ProductName", title),
        ("ProductVersion", VERSION),
    ] {
        strings.extend_from_slice(&text_block(key, value));
    }
    let table = block("040904B0", 1, &[], 0, &strings);
    let file_info = block("StringFileInfo", 1, &[], 0, &table);
    let translation = block("Translation", 0, &[0x09, 0x04, 0xb0, 0x04], 4, &[]);
    let var_info = block("VarFileInfo", 1, &[], 0, &translation);

    // VS_FIXEDFILEINFO: signature, version numbers, platform, flags.
    let mut fixed = Vec::new();
    for value in [
        0xFEEF_04BDu32,
        0x0001_0000,
        0x0001_0000,
        0,
        0x0001_0000,
        0,
        0x3F,
        0,
        0x0004_0004,
        1,
        0,
        0,
        0,
    ] {
        fixed.extend_from_slice(&value.to_le_bytes());
    }

    let mut children = file_info;
    children.extend_from_slice(&var_info);
    block("VS_VERSION_INFO", 0, &fixed, fixed.len() as u16, &children)
}
