//! Just enough PNG reading and icon drawing for the build step, so the
//! program can wear the logo without any image library being compiled first.

use std::io::Write as _;

pub struct Image {
    pub w: u32,
    pub h: u32,
    /// RGBA, row by row.
    px: Vec<u8>,
}

impl Image {
    pub fn new(w: u32, h: u32) -> Image {
        Image {
            w,
            h,
            px: vec![0xff; (w * h * 4) as usize],
        }
    }

    fn get(&self, x: u32, y: u32) -> [f64; 4] {
        let i = ((y * self.w + x) * 4) as usize;
        [
            self.px[i] as f64,
            self.px[i + 1] as f64,
            self.px[i + 2] as f64,
            self.px[i + 3] as f64,
        ]
    }

    fn put(&mut self, x: u32, y: u32, c: [f64; 4]) {
        let i = ((y * self.w + x) * 4) as usize;
        for (n, v) in c.iter().enumerate() {
            self.px[i + n] = v.round().clamp(0.0, 255.0) as u8;
        }
    }

    /// Draws `small` over this picture, blending by its own alpha.
    pub fn overlay(&mut self, small: &Image, ox: u32, oy: u32) {
        for y in 0..small.h {
            for x in 0..small.w {
                let (dx, dy) = (ox + x, oy + y);
                if dx >= self.w || dy >= self.h {
                    continue;
                }
                let s = small.get(x, y);
                let a = s[3] / 255.0;
                if a <= 0.0 {
                    continue;
                }
                let under = self.get(dx, dy);
                let mix = |i: usize| s[i] * a + under[i] * (1.0 - a);
                self.put(dx, dy, [mix(0), mix(1), mix(2), 255.0]);
            }
        }
    }

    /// Nearest-neighbour resize, which is honest enough for small icons.
    pub fn resize(&self, w: u32, h: u32) -> Image {
        let mut out = Image::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let sx = (x * self.w / w).min(self.w - 1);
                let sy = (y * self.h / h).min(self.h - 1);
                out.put(x, y, self.get(sx, sy));
            }
        }
        out
    }

    /// A PNG file of this picture (colour type 6, filter 0, zlib stored blocks).
    pub fn encode(&self) -> Vec<u8> {
        let mut raw = Vec::new();
        for y in 0..self.h {
            raw.push(0);
            let start = (y * self.w * 4) as usize;
            raw.extend_from_slice(&self.px[start..start + (self.w * 4) as usize]);
        }
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut head = Vec::new();
        head.extend_from_slice(&self.w.to_be_bytes());
        head.extend_from_slice(&self.h.to_be_bytes());
        head.extend_from_slice(&[8, 6, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &head);
        chunk(&mut out, b"IDAT", &zlib(&raw));
        chunk(&mut out, b"IEND", &[]);
        out
    }
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut body = kind.to_vec();
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(&body).to_be_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (n, slot) in table.iter_mut().enumerate() {
        let mut c = n as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB88320 ^ (c >> 1) } else { c >> 1 };
        }
        *slot = c;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for b in data {
        crc = table[((crc ^ *b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

/// zlib with stored (uncompressed) blocks, which needs no compressor.
fn zlib(raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut left = raw;
    while !left.is_empty() {
        let take = left.len().min(0xFFFF);
        let last = take == left.len();
        out.push(if last { 1 } else { 0 });
        out.write_all(&(take as u16).to_le_bytes()).unwrap();
        out.write_all(&(!(take as u16)).to_le_bytes()).unwrap();
        out.extend_from_slice(&left[..take]);
        left = &left[take..];
    }
    out.extend_from_slice(&adler(raw).to_be_bytes());
    out
}

fn adler(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for byte in data {
        a = (a + *byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// The light part of the logo picture, cropped to the mark above the wordmark
/// and its surroundings dropped, mirroring what the app itself does.
pub fn logo_crop() -> Image {
    let bytes = include_bytes!("logo.png");
    let Some(full) = decode(bytes) else {
        return Image::new(8, 8);
    };
    let scan_bottom = (full.h as f64 * 0.64) as u32;
    let inked = |p: [f64; 4]| p[3] > 24.0 && !(p[0] > 242.0 && p[1] > 242.0 && p[2] > 242.0);
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (full.w, 0u32, scan_bottom, 0u32);
    for y in 0..scan_bottom {
        for x in 0..full.w {
            if inked(full.get(x, y)) {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    if max_x <= min_x || max_y <= min_y {
        return full.resize(256, 170);
    }
    let pad = ((max_x - min_x) as f64 * 0.05) as u32 + 4;
    let x0 = min_x.saturating_sub(pad);
    let y0 = min_y.saturating_sub(pad);
    let x1 = (max_x + pad).min(full.w);
    let y1 = (max_y + pad).min(full.h);
    let mut out = Image::new(x1 - x0, y1 - y0);
    for y in 0..(y1 - y0) {
        for x in 0..(x1 - x0) {
            out.put(x, y, full.get(x0 + x, y0 + y));
        }
    }
    out
}

/// A PNG decoder for 8-bit RGB and RGBA, non-interlaced: what the logo is.
fn decode(data: &[u8]) -> Option<Image> {
    if !data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let (mut w, mut h, mut colour, mut depth) = (0u32, 0u32, 0u8, 0u8);
    let mut idat = Vec::new();
    let mut at = 8;
    while at + 8 <= data.len() {
        let len = u32::from_be_bytes(data[at..at + 4].try_into().ok()?) as usize;
        let kind = &data[at + 4..at + 8];
        let body = data.get(at + 8..at + 8 + len)?;
        match kind {
            b"IHDR" => {
                w = u32::from_be_bytes(body[0..4].try_into().ok()?);
                h = u32::from_be_bytes(body[4..8].try_into().ok()?);
                depth = body[8];
                colour = body[9];
                if body[12] != 0 {
                    return None; // interlaced
                }
            }
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        at += 12 + len;
    }
    if depth != 8 || !matches!(colour, 2 | 6) || w == 0 || h == 0 || w > 4096 || h > 4096 {
        return None;
    }
    let channels = if colour == 6 { 4 } else { 3 };
    let stride = (w as usize) * channels;
    let raw = inflate(&idat)?;
    let mut out = Image::new(w, h);
    let mut prev = vec![0u8; stride];
    for y in 0..h as usize {
        let line = raw.get(y * (stride + 1)..(y + 1) * (stride + 1))?;
        let filter = line[0];
        let mut row = line[1..].to_vec();
        for x in 0..stride {
            let a = if x >= channels { row[x - channels] as i32 } else { 0 };
            let b = prev[x] as i32;
            let c = if x >= channels { prev[x - channels] as i32 } else { 0 };
            let v = row[x] as i32;
            row[x] = match filter {
                0 => v,
                1 => v.wrapping_add(a),
                2 => v.wrapping_add(b),
                3 => v.wrapping_add((a + b) / 2),
                4 => {
                    let p = a + b - c;
                    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                    v.wrapping_add(if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    })
                }
                _ => v,
            } as u8;
        }
        for x in 0..w as usize {
            let (r, g, b, al) = (
                row[x * channels],
                row[x * channels + 1],
                row[x * channels + 2],
                if channels == 4 { row[x * channels + 3] } else { 255 },
            );
            out.put(x as u32, y as u32, [r as f64, g as f64, b as f64, al as f64]);
        }
        prev = line[1..].to_vec();
    }
    Some(out)
}

/// The subset of zlib a PNG writer produces: fixed or stored blocks.
fn inflate(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 2 {
        return None;
    }
    let mut out = Vec::new();
    let at = 2;
    let mut bits = Bits { data, at, bit: 0 };
    loop {
        let last = bits.take(1)?;
        match bits.take(2)? {
            0 => {
                bits.align();
                let len = bits.take(16)? as usize;
                bits.take(16)?;
                for _ in 0..len {
                    out.push(bits.take(8)? as u8);
                }
            }
            1 => huffman(&mut bits, &fixed(), &fixed_dist(), &mut out)?,
            2 => {
                let (lit, dist) = dynamic(&mut bits)?;
                huffman(&mut bits, &lit, &dist, &mut out)?;
            }
            _ => return None,
        }
        if last == 1 {
            return Some(out);
        }
    }
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    bit: u32,
}

impl Bits<'_> {
    fn take(&mut self, n: u32) -> Option<u32> {
        let mut v = 0u32;
        for i in 0..n {
            let byte = *self.data.get(self.at)?;
            v |= (((byte >> self.bit) & 1) as u32) << i;
            self.bit += 1;
            if self.bit == 8 {
                self.bit = 0;
                self.at += 1;
            }
        }
        Some(v)
    }

    fn align(&mut self) {
        if self.bit > 0 {
            self.bit = 0;
            self.at += 1;
        }
    }
}

fn fixed() -> Vec<(u16, u8)> {
    let mut t = Vec::new();
    for n in 0..288u16 {
        let (code, len) = match n {
            0..=143 => (0x30 + n, 8),
            144..=255 => (0x190 + (n - 144) as u16, 9),
            256..=279 => (n - 256, 7),
            _ => (0xC0 + n - 280, 8),
        };
        t.push((code, len));
    }
    t
}

fn fixed_dist() -> Vec<(u16, u8)> {
    (0..30).map(|n| (n as u16, 5u8)).collect()
}

fn rev(code: u16, len: u8) -> u16 {
    let mut out = 0;
    for i in 0..len {
        out |= ((code >> i) & 1) << (len - 1 - i);
    }
    out
}

fn decode_one(bits: &mut Bits, table: &[(u16, u8)]) -> Option<u16> {
    let mut code = 0u16;
    for len in 1..=15u8 {
        code |= (bits.take(1)? as u16) << (len - 1);
        for (n, (c, l)) in table.iter().enumerate() {
            if *l == len && rev(*c, *l) == code {
                return Some(n as u16);
            }
        }
    }
    None
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

fn huffman(
    bits: &mut Bits,
    lit: &[(u16, u8)],
    dist: &[(u16, u8)],
    out: &mut Vec<u8>,
) -> Option<()> {
    loop {
        match decode_one(bits, lit)? {
            n @ 0..=255 => out.push(n as u8),
            256 => return Some(()),
            n if (257..=285).contains(&n) => {
                let i = (n - 257) as usize;
                let len = LEN_BASE[i] as usize + bits.take(LEN_EXTRA[i] as u32)? as usize;
                let d = decode_one(bits, dist)? as usize;
                let back = DIST_BASE[d] as usize + bits.take(DIST_EXTRA[d] as u32)? as usize;
                if back > out.len() {
                    return None;
                }
                for _ in 0..len {
                    let b = out[out.len() - back];
                    out.push(b);
                }
            }
            _ => return None,
        }
    }
}

/// The code-length alphabet order used by dynamic blocks.
const ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

fn dynamic(bits: &mut Bits) -> Option<(Vec<(u16, u8)>, Vec<(u16, u8)>)> {
    let hlit = bits.take(5)? as usize + 257;
    let hdist = bits.take(5)? as usize + 1;
    let hclen = bits.take(4)? as usize + 4;
    let mut lens = vec![0u8; 19];
    for i in 0..hclen {
        lens[ORDER[i]] = bits.take(3)? as u8;
    }
    let mut table = Vec::new();
    let mut code = 0u16;
    for len in 1..=7u8 {
        for (n, l) in lens.iter().enumerate() {
            if *l == len {
                table.push((code, len));
                code += 1;
                let _ = n;
            }
        }
        code <<= 1;
    }
    // Rebuild with canonical codes in symbol order.
    let mut canon: Vec<(u16, u8)> = vec![(0, 0); 19];
    let mut counts = [0u16; 16];
    for l in &lens {
        if *l > 0 {
            counts[*l as usize] += 1;
        }
    }
    let mut next = [0u16; 16];
    let mut c = 0u16;
    for len in 1..16usize {
        c = (c + counts[len - 1]) << 1;
        next[len] = c;
    }
    for (n, l) in lens.iter().enumerate() {
        if *l > 0 {
            canon[n] = (next[*l as usize], *l);
            next[*l as usize] += 1;
        }
    }

    let mut all = Vec::new();
    while all.len() < hlit + hdist {
        match decode_one(bits, &canon)? {
            n @ 0..=15 => all.push(n as u8),
            16 => {
                let prev = *all.last()?;
                for _ in 0..3 + bits.take(2)? {
                    all.push(prev);
                }
            }
            17 => {
                for _ in 0..3 + bits.take(3)? {
                    all.push(0);
                }
            }
            _ => {
                for _ in 0..11 + bits.take(7)? {
                    all.push(0);
                }
            }
        }
    }
    all.truncate(hlit + hdist);
    Some((canonical(&all[..hlit]), canonical(&all[hlit..])))
}

fn canonical(lens: &[u8]) -> Vec<(u16, u8)> {
    let mut counts = [0u16; 16];
    for l in lens {
        if *l > 0 {
            counts[*l as usize] += 1;
        }
    }
    let mut next = [0u16; 16];
    let mut c = 0u16;
    for len in 1..16usize {
        c = (c + counts[len - 1]) << 1;
        next[len] = c;
    }
    let mut out = vec![(0u16, 0u8); lens.len()];
    for (n, l) in lens.iter().enumerate() {
        if *l > 0 {
            out[n] = (next[*l as usize], *l);
            next[*l as usize] += 1;
        }
    }
    out
}
