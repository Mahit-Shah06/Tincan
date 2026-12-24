use image::RgbaImage;
use std::f32::consts::{PI, TAU};

pub type Rgb = [f32; 3];

const LETTERS: [[u8; 5]; 95] = [
    [0x00, 0x00, 0x00, 0x00, 0x00],
    [0x00, 0x00, 0x5F, 0x00, 0x00],
    [0x00, 0x07, 0x00, 0x07, 0x00],
    [0x14, 0x7F, 0x14, 0x7F, 0x14],
    [0x24, 0x2A, 0x7F, 0x2A, 0x12],
    [0x23, 0x13, 0x08, 0x64, 0x62],
    [0x36, 0x49, 0x56, 0x20, 0x50],
    [0x00, 0x00, 0x07, 0x00, 0x00],
    [0x00, 0x1C, 0x22, 0x41, 0x00],
    [0x00, 0x41, 0x22, 0x1C, 0x00],
    [0x2A, 0x1C, 0x7F, 0x1C, 0x2A],
    [0x08, 0x08, 0x3E, 0x08, 0x08],
    [0x00, 0x80, 0x60, 0x00, 0x00],
    [0x08, 0x08, 0x08, 0x08, 0x08],
    [0x00, 0x00, 0x40, 0x00, 0x00],
    [0x20, 0x10, 0x08, 0x04, 0x02],
    [0x3E, 0x51, 0x49, 0x45, 0x3E],
    [0x00, 0x42, 0x7F, 0x40, 0x00],
    [0x62, 0x51, 0x49, 0x49, 0x46],
    [0x22, 0x41, 0x49, 0x49, 0x36],
    [0x18, 0x14, 0x12, 0x7F, 0x10],
    [0x27, 0x45, 0x45, 0x45, 0x39],
    [0x3C, 0x4A, 0x49, 0x49, 0x30],
    [0x01, 0x71, 0x09, 0x05, 0x03],
    [0x36, 0x49, 0x49, 0x49, 0x36],
    [0x06, 0x49, 0x49, 0x29, 0x1E],
    [0x00, 0x00, 0x14, 0x00, 0x00],
    [0x00, 0x40, 0x34, 0x00, 0x00],
    [0x08, 0x14, 0x22, 0x41, 0x00],
    [0x14, 0x14, 0x14, 0x14, 0x14],
    [0x00, 0x41, 0x22, 0x14, 0x08],
    [0x02, 0x01, 0x59, 0x09, 0x06],
    [0x3E, 0x41, 0x5D, 0x59, 0x4E],
    [0x7E, 0x09, 0x09, 0x09, 0x7E],
    [0x7F, 0x49, 0x49, 0x49, 0x36],
    [0x3E, 0x41, 0x41, 0x41, 0x22],
    [0x7F, 0x41, 0x41, 0x41, 0x3E],
    [0x7F, 0x49, 0x49, 0x49, 0x41],
    [0x7F, 0x09, 0x09, 0x09, 0x01],
    [0x3E, 0x41, 0x49, 0x49, 0x7A],
    [0x7F, 0x08, 0x08, 0x08, 0x7F],
    [0x00, 0x41, 0x7F, 0x41, 0x00],
    [0x20, 0x40, 0x41, 0x3F, 0x01],
    [0x7F, 0x08, 0x14, 0x22, 0x41],
    [0x7F, 0x40, 0x40, 0x40, 0x40],
    [0x7F, 0x02, 0x0C, 0x02, 0x7F],
    [0x7F, 0x04, 0x08, 0x10, 0x7F],
    [0x3E, 0x41, 0x41, 0x41, 0x3E],
    [0x7F, 0x09, 0x09, 0x09, 0x06],
    [0x3E, 0x41, 0x51, 0x21, 0x5E],
    [0x7F, 0x09, 0x19, 0x29, 0x46],
    [0x26, 0x49, 0x49, 0x49, 0x32],
    [0x01, 0x01, 0x7F, 0x01, 0x01],
    [0x3F, 0x40, 0x40, 0x40, 0x3F],
    [0x1F, 0x20, 0x40, 0x20, 0x1F],
    [0x3F, 0x40, 0x38, 0x40, 0x3F],
    [0x63, 0x14, 0x08, 0x14, 0x63],
    [0x07, 0x08, 0x70, 0x08, 0x07],
    [0x61, 0x51, 0x49, 0x45, 0x43],
    [0x00, 0x7F, 0x41, 0x41, 0x00],
    [0x02, 0x04, 0x08, 0x10, 0x20],
    [0x00, 0x41, 0x41, 0x7F, 0x00],
    [0x04, 0x02, 0x01, 0x02, 0x04],
    [0x40, 0x40, 0x40, 0x40, 0x40],
    [0x00, 0x01, 0x02, 0x00, 0x00],
    [0x20, 0x54, 0x54, 0x54, 0x78],
    [0x7F, 0x48, 0x44, 0x44, 0x38],
    [0x38, 0x44, 0x44, 0x44, 0x28],
    [0x38, 0x44, 0x44, 0x48, 0x7F],
    [0x38, 0x54, 0x54, 0x54, 0x18],
    [0x08, 0x7E, 0x09, 0x01, 0x00],
    [0x18, 0xA4, 0xA4, 0xA4, 0x7C],
    [0x7F, 0x08, 0x04, 0x04, 0x78],
    [0x00, 0x00, 0x7D, 0x00, 0x00],
    [0x40, 0x80, 0x84, 0x7D, 0x00],
    [0x7F, 0x10, 0x28, 0x44, 0x00],
    [0x00, 0x3F, 0x40, 0x00, 0x00],
    [0x7C, 0x04, 0x78, 0x04, 0x78],
    [0x7C, 0x08, 0x04, 0x04, 0x78],
    [0x38, 0x44, 0x44, 0x44, 0x38],
    [0xFC, 0x24, 0x24, 0x24, 0x18],
    [0x18, 0x24, 0x24, 0x24, 0xFC],
    [0x7C, 0x08, 0x04, 0x04, 0x00],
    [0x48, 0x54, 0x54, 0x54, 0x24],
    [0x04, 0x3F, 0x44, 0x40, 0x00],
    [0x3C, 0x40, 0x40, 0x20, 0x7C],
    [0x1C, 0x20, 0x40, 0x20, 0x1C],
    [0x3C, 0x40, 0x30, 0x40, 0x3C],
    [0x44, 0x28, 0x10, 0x28, 0x44],
    [0x1C, 0xA0, 0xA0, 0xA0, 0x7C],
    [0x44, 0x64, 0x54, 0x4C, 0x44],
    [0x08, 0x36, 0x41, 0x41, 0x00],
    [0x00, 0x00, 0x7F, 0x00, 0x00],
    [0x00, 0x41, 0x41, 0x36, 0x08],
    [0x10, 0x08, 0x08, 0x10, 0x08],
];

const CREATURES: [[&str; 12]; 12] = [
    [
        ".a.....", ".aa....", ".aca...", ".aaaaaa", "aaaaaaa", "aabaaab", "aakaaab", "aaaaabc", "laaabbb", ".laabbk",
        "..aaabb", "...aaaa",
    ],
    [
        "a......", "aa.....", "aba....", "abaaaaa", "aaaaaaa", "aaaaaaa", "aakaaaa", "bbaaaaa", "bbbbaaa", ".bbbbaa",
        "..bbbba", "....bbk",
    ],
    [
        ".aa....", "acca...", "acaaaaa", ".aaaaaa", "aaaaaaa", "aaaaaaa", "aakaaaa", "aaaaabb", "aaaabbk", "aaaabbk",
        ".aaaabb", "..aaaaa",
    ],
    [
        "..aa...", ".aba...", ".aba...", ".aba...", ".abaaaa", "..aaaaa", ".aaaaaa", ".aakaaa", ".aaaaac", ".aaaabb",
        "..aaabb", "...aaaa",
    ],
    [
        ".......", ".aaa...", "abbba..", "abkba..", "abbbaaa", "aaaaaaa", "aaaaaaa", "akaaaaa", "aakkkkk", "aaabbbb",
        ".aabbbb", "..aaaaa",
    ],
    [
        "a.....", "aaa....", "aaaaaaa", "abbbaaa", "bbbbbaa", "bbkkbac", "bbkkbcc", "abbbacc", "aaaaaac", "alalala",
        "aalalal", ".aaaaaa",
    ],
    [
        ".aa....", ".aca...", ".aaaaaa", "aaaaaaa", "aaaaaaa", "aakaaaa", "aaaaaaa", "aaaaccc", "caaackc", "caaaccc",
        ".aaaaaa", "..aaaaa",
    ],
    [
        ".kk....", "kkkk...", "kkkbbbb", ".kbbbbb", "bbbbbbb", "bbkkbbb", "bkkakbb", "bkkkbbb", "bbbbbkk", "bbbbbbk",
        ".bbbbkb", "..bbbbb",
    ],
    [
        "...kkkk", "..kkkkk", ".kkkkkk", ".kkbbkk", ".kbbbbk", ".kbkbbb", ".kbbbcc", ".kbbbbc", "kkbbbbb", "kkbbbbb",
        ".kkbbbb", "..ccckk",
    ],
    [
        ".aaa...", "aacca..", "accca..", "acccaaa", "aacaaaa", ".aaaaaa", ".aakaaa", ".aaaaaa", ".aaaabb", "..aaabc",
        "...aaab", "....aaa",
    ],
    [
        "......c", "......k", ".aaaaaa", "aabbbbb", "abbbbbb", "abkkbbb", "abkkbbb", "abbbbbb", "abbkkkk", "aabbbbb",
        ".aaaaaa", "..k.kaa",
    ],
    [
        "..ccccc", ".cccccc", "cclcccc", "ccaaaaa", "ccaaaaa", "ccakaaa", "ccaaaaa", "ccaaabb", "ccaabbk", ".ccaabb",
        "..cccaa", "...cccc",
    ],
];

const THREADS: [[u32; 4]; 8] = [
    [0xF08A24, 0xFFF3DC, 0xF3A0B4, 0xB95A10],
    [0x9AA5B8, 0xF4F6FA, 0xF2A7B8, 0x68748C],
    [0xF4C531, 0xFFF6D6, 0xE8703A, 0xBC8A12],
    [0xF4F1EA, 0xFFFFFF, 0xF19BB0, 0xB9B4A8],
    [0x8A5A3A, 0xF1D9B4, 0xE59A6C, 0x5E3A22],
    [0x79B84A, 0xEAF6C8, 0xF2CB3A, 0x4C7F2A],
    [0xF08FA8, 0xFFE3E9, 0xC94F72, 0xC05F7C],
    [0x62B6CF, 0xE6F7FB, 0xF5B53C, 0x35809A],
];

const FELTS: [(u32, u32); 8] = [
    (0xC4283A, 0xF6C945),
    (0x1F4FA8, 0xF4F1EA),
    (0x1E6B4C, 0xF2A53A),
    (0xF2B632, 0xC4283A),
    (0x5B2F73, 0xF08FA8),
    (0xEE7F9A, 0x1F4FA8),
    (0x1D7F8C, 0xF6C945),
    (0x23305C, 0xEE6A3A),
];

const MEDALS: [([&str; 11], u8, (u32, u32)); 6] = [
    (
        [
            "..rr...rr..",
            ".rrrr.rrrr.",
            "rrwrrrrrrrr",
            "rwrrrrrrrrr",
            "rrrrrrrrrrr",
            "rrrrrrrrrrr",
            ".rrrrrrrrr.",
            "..rrrrrrr..",
            "...rrrrr...",
            "....rrr....",
            ".....r.....",
        ],
        0,
        (0xF4F1EA, 0xC4283A),
    ),
    (
        [
            ".....yy....",
            ".....yyy...",
            "....yyy....",
            "....yyy....",
            "rr.yyyyyyy.",
            "rryyyyyyyyy",
            "rryyyyyoooo",
            "rryyyyyyyyy",
            "rryyyyyoooo",
            "rryyyyyyyy.",
            "rr.yyyyyy..",
        ],
        1,
        (0x1F4FA8, 0xF4F1EA),
    ),
    (
        [
            "...yyyyy...",
            ".yyyyyyyyy.",
            ".yykyyykyy.",
            "yykykykykyy",
            "yyyyyyyyyyy",
            "yykkkkkkkyy",
            "yykwwwwwkyy",
            "yyykrrrkyyy",
            ".yyykkkyyy.",
            ".yyyyyyyyy.",
            "...yyyyy...",
        ],
        2,
        (0x5B2F73, 0xF08FA8),
    ),
    (
        [
            "...w...r..y",
            ".y...w.....",
            ".....w..w..",
            "...o....r..",
            "..rr..y...o",
            ".rryr...w..",
            ".rrryr.....",
            ".ryrrry..y.",
            "rrryrr.....",
            "rryrr......",
            "rrr........",
        ],
        3,
        (0x1D7F8C, 0xF6C945),
    ),
    (
        [
            ".....r.....",
            "....rr.....",
            "....rrr....",
            ".r.rrorr...",
            ".rrroorr.r.",
            ".rroooorrr.",
            "rrooyyoorrr",
            "rrooyyyoorr",
            "rroyywyyorr",
            ".rroywyorr.",
            "..rrrrrrr..",
        ],
        0,
        (0x23305C, 0xEE6A3A),
    ),
    (
        [
            "...bbbbb...",
            ".bbbbbbbbb.",
            ".bbbbbbbbb.",
            "bbkkbbbkkbb",
            "bbkkbbbkkbb",
            "bbwbbbbbbbb",
            "bbwbkkkbbbb",
            "bbbkbbbkbbb",
            ".bkbbbbbkb.",
            ".bbbbbbbbb.",
            "...bbbbb...",
        ],
        0,
        (0xF2B632, 0x1F4FA8),
    ),
];

const DARK: u32 = 0x1B1730;

pub fn rgb(hex: u32) -> Rgb {
    [16, 8, 0].map(|shift| ((hex >> shift) & 255) as f32 / 255.)
}

pub fn felt(key: &[u8; 32]) -> (u32, u32) {
    FELTS[key[0] as usize % FELTS.len()]
}

fn noise(x: usize, y: usize) -> f32 {
    let mut n = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
    ((n ^ (n >> 13)) & 0xFFFF) as f32 / 65535.
}

pub struct Linen {
    pub width: usize,
    pub height: usize,
    pixels: Vec<[f32; 4]>,
}

impl Linen {
    fn new(width: usize, height: usize) -> Self {
        Self { width, height, pixels: vec![[0.; 4]; width * height] }
    }

    fn lay(&mut self, x: usize, y: usize, color: Rgb, cover: f32) {
        let pixel = &mut self.pixels[y * self.width + x];
        for (under, over) in pixel.iter_mut().zip([color[0], color[1], color[2], 1.]) {
            *under = *under * (1. - cover) + over * cover;
        }
    }

    fn near(&self, from: (f32, f32), to: (f32, f32), reach: f32) -> impl Iterator<Item = (usize, usize)> + use<> {
        let span = |a: f32, b: f32, most: usize| {
            let low = (a.min(b) - reach).floor().max(0.) as usize;
            low..((a.max(b) + reach).ceil().max(0.) as usize).min(most)
        };
        let (across, down) = (span(from.0, to.0, self.width), span(from.1, to.1, self.height));
        down.flat_map(move |y| across.clone().map(move |x| (x, y)))
    }

    fn thread(&mut self, from: (f32, f32), to: (f32, f32), radius: f32, color: Rgb) {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let length = dx.hypot(dy).max(0.01);
        let along = |x: f32, y: f32| ((x - from.0) * dx + (y - from.1) * dy) / length;
        let across = |x: f32, y: f32| ((x - from.0) * dy - (y - from.1) * dx) / length;
        let cover = |x: f32, y: f32| {
            let at = along(x, y).clamp(0., length);
            let slim = radius * (0.72 + 0.28 * (at / length * PI).sin());
            let away = (x - from.0 - dx * at / length).hypot(y - from.1 - dy * at / length);
            (slim - away + 0.5).clamp(0., 1.)
        };
        for (x, y) in self.near(from, to, radius * 2. + 1.) {
            let (u, v) = (x as f32 + 0.5, y as f32 + 0.5);
            let shade = cover(u - radius * 0.35, v - radius * 0.6);
            if shade > 0. {
                self.lay(x, y, [0.04, 0.03, 0.1], shade * 0.32);
            }
        }
        for (x, y) in self.near(from, to, radius + 1.) {
            let (u, v) = (x as f32 + 0.5, y as f32 + 0.5);
            let covered = cover(u, v);
            if covered > 0. {
                let side = (across(u, v) / radius).clamp(-1., 1.);
                let round = 1. - side * side;
                let twist = (along(u, v) / radius * 2.3 + side * 1.9).sin();
                let light = 0.74 + 0.27 * round + if radius > 1.2 { 0.09 * twist } else { 0. };
                self.lay(x, y, color.map(|part| (part * light + 0.05 * round).min(1.)), covered);
            }
        }
    }

    fn cross(&mut self, left: f32, top: f32, cell: f32, thick: f32, color: Rgb) {
        if cell < 3. {
            for (x, y) in self.near((left, top), (left + cell, top + cell), 0.) {
                let part = |at: usize, from: f32| ((at + 1) as f32).min(from + cell) - (at as f32).max(from);
                self.lay(x, y, color, part(x, left).clamp(0., 1.) * part(y, top).clamp(0., 1.));
            }
            return;
        }
        let (inset, radius) = (cell * 0.12, cell * thick);
        let (right, bottom) = (left + cell - inset, top + cell - inset);
        self.thread((left + inset, top + inset), (right, bottom), radius, color.map(|part| part * 0.9));
        self.thread((left + inset, bottom), (right, top + inset), radius, color);
    }

    pub fn bgra(&self) -> Vec<u8> {
        let byte = |part: f32, alpha: f32| (part / alpha.max(0.001) * 255.).round().clamp(0., 255.) as u8;
        self.pixels.iter().flat_map(|[r, g, b, a]| [byte(*b, *a), byte(*g, *a), byte(*r, *a), byte(*a, 1.)]).collect()
    }
}

fn outline(kind: u8, angle: f32) -> f32 {
    match kind % 4 {
        0 => 1.,
        1 => (angle.cos().powi(4) + angle.sin().powi(4)).powf(-0.25) * 0.93,
        2 => 0.95 + 0.05 * (angle * 8.).cos(),
        _ => (PI / 6.).cos() / ((angle.rem_euclid(PI / 3.)) - PI / 6.).cos() * 0.35 + 0.67,
    }
}

fn seen(photo: &RgbaImage, size: usize, x: usize, y: usize) -> Rgb {
    let side = photo.width().min(photo.height()) as f32;
    let left = (photo.width() as f32 - side) / 2.;
    let top = (photo.height() as f32 - side) / 2.;
    let scale = side / size as f32;
    let samples = scale.ceil().max(1.) as usize;
    let mut sum = [0.; 3];
    for (n, m) in (0..samples).flat_map(|n| (0..samples).map(move |m| (n, m))) {
        let part = |at: usize, step: usize| (at as f32 + (step as f32 + 0.5) / samples as f32) * scale;
        let across = ((left + part(x, n)) as u32).min(photo.width() - 1);
        let down = ((top + part(y, m)) as u32).min(photo.height() - 1);
        let pixel = photo.get_pixel(across, down).0;
        sum.iter_mut().zip(pixel).for_each(|(sum, part)| *sum += f32::from(part) / 255.);
    }
    sum.map(|part| part / (samples * samples) as f32)
}

fn blank(size: usize, kind: u8, (ground, trim): (u32, u32), photo: Option<&RgbaImage>) -> Linen {
    let mut linen = Linen::new(size, size);
    let middle = size as f32 / 2.;
    let reach = middle * 0.95;
    let (ground, trim) = (rgb(ground), rgb(trim));
    let shape = |angle: f32| reach * outline(kind, angle);
    for y in 0..size {
        for x in 0..size {
            let (u, v) = (x as f32 + 0.5 - middle, y as f32 + 0.5 - middle);
            let inside = (shape(v.atan2(u)) * 0.95 - u.hypot(v) + 0.5).clamp(0., 1.);
            if inside > 0. {
                let light = 0.93 + 0.1 * noise(x, y) + 0.05 * noise(x / 3, y / 2) - 0.09 * (v / middle);
                let color = match photo {
                    Some(photo) => seen(photo, size, x, y),
                    None => ground.map(|part| (part * light).min(1.)),
                };
                linen.lay(x, y, color, inside);
            }
        }
    }
    let thick = (size as f32 * 0.021).max(0.8);
    let stitches = (TAU * reach / (thick * 1.75)).round() as usize;
    for n in 0..stitches {
        let angle = n as f32 / stitches as f32 * TAU;
        let at = |angle: f32, part: f32| {
            let far = shape(angle) * part;
            (middle + angle.cos() * far, middle + angle.sin() * far)
        };
        linen.thread(at(angle, 0.86), at(angle + 0.05, 0.985), thick, trim);
    }
    linen
}

pub fn medal(which: usize, size: usize) -> Linen {
    let (art, kind, felts) = &MEDALS[which];
    let mut linen = blank(size, *kind, *felts, None);
    let cell = size as f32 * 0.62 / 11.;
    let edge = (size as f32 - cell * 11.) / 2.;
    for (row, line) in art.iter().enumerate() {
        for (column, mark) in line.bytes().enumerate() {
            let color = match mark {
                b'r' => 0xD42A2E,
                b'o' => 0xF08A24,
                b'y' => 0xF4C531,
                b'b' => 0x62B6CF,
                b'w' => 0xFFFFFF,
                b'k' => DARK,
                _ => continue,
            };
            linen.cross(edge + column as f32 * cell, edge + row as f32 * cell, cell, 0.25, rgb(color));
        }
    }
    linen
}

pub fn patch(key: &[u8; 32], size: usize, photo: Option<&RgbaImage>) -> Linen {
    let mut linen = blank(size, key[1], felt(key), photo);
    if photo.is_some() {
        return linen;
    }
    let middle = size as f32 / 2.;
    let creature = &CREATURES[key[2] as usize % CREATURES.len()];
    let mut threads = THREADS[key[3] as usize % THREADS.len()];
    let close = |a: u32, b: u32| rgb(a).iter().zip(rgb(b)).map(|(a, b)| (a - b).abs()).sum::<f32>() < 0.95;
    let mut next = key[3] as usize;
    while close(threads[0], felt(key).0) {
        next += 1;
        threads = THREADS[next % THREADS.len()];
    }
    let cell = size as f32 * 0.6 / 13.;
    let (left, top) = (middle - cell * 6.5, middle - cell * 6.2);
    for (row, line) in creature.iter().enumerate() {
        let line = line.as_bytes();
        for column in 0..13_usize {
            let from_middle = column.abs_diff(6);
            let Some(mark) = (line.len() > from_middle).then(|| line[line.len() - 1 - from_middle]) else { continue };
            let color = match mark {
                b'a' => threads[0],
                b'b' => threads[1],
                b'c' => threads[2],
                b'l' => threads[3],
                b'k' => DARK,
                _ => continue,
            };
            linen.cross(left + column as f32 * cell, top + row as f32 * cell, cell, 0.25, rgb(color));
        }
    }
    linen
}

pub fn can_stitch(text: &str) -> bool {
    text.bytes().all(|byte| (32..127).contains(&byte))
}

pub fn span(text: &str) -> usize {
    text.bytes().map(|letter| columns(letter).len()).sum::<usize>().max(1)
}

pub fn letters(text: &str, cell: f32, color: Rgb) -> Linen {
    let columns: Vec<u8> = text.bytes().flat_map(columns).collect();
    let length = columns.len().saturating_sub(1).max(1);
    let mut linen = Linen::new((length as f32 * cell).ceil() as usize + 2, (cell * 8.).ceil() as usize + 2);
    for (n, column) in columns.iter().enumerate() {
        for row in (0..8).filter(|row| column >> row & 1 == 1) {
            linen.cross(n as f32 * cell, row as f32 * cell, cell, 0.27, color);
        }
    }
    linen
}

fn columns(letter: u8) -> Vec<u8> {
    if letter == b' ' {
        return vec![0; 3];
    }
    let columns = LETTERS[letter as usize - 32];
    let used = |column: &u8| *column != 0;
    let first = columns.iter().position(used).unwrap_or(0);
    let last = columns.iter().rposition(used).unwrap_or(0);
    columns[first..=last].iter().copied().chain([0]).collect()
}

pub fn weave(size: usize, cell: f32) -> Linen {
    let mut linen = Linen::new(size, size);
    let count = (size as f32 / cell).round().max(1.);
    let cell = size as f32 / count;
    for y in 0..size {
        for x in 0..size {
            let (u, v) = ((x as f32 + 0.5) / cell, (y as f32 + 0.5) / cell);
            let over = ((u.floor() + v.floor()) as usize).is_multiple_of(2);
            let (a, b) = (u.fract() - 0.5, v.fract() - 0.5);
            let round = if over { 1. - 4. * a * a } else { 1. - 4. * b * b };
            let hole = (a.abs().max(b.abs()) * 2.).powi(6);
            let light = 0.05 * round - 0.075 * hole * round.min(1.) - 0.03 + 0.025 * (noise(x, y) - 0.5);
            let color = if light > 0. { [1.; 3] } else { [0.05, 0.03, 0.15] };
            linen.lay(x, y, color, light.abs() * 1.6);
        }
    }
    linen
}

pub fn sampler(code: &[u8; 32], size: usize, colors: [Rgb; 4]) -> Linen {
    const SIDE: usize = 13;
    let mut linen = Linen::new(size, size);
    let cell = size as f32 / SIDE as f32;
    let half = SIDE.div_ceil(2);
    for row in 0..SIDE {
        for column in 0..SIDE {
            let (x, y) = (column.min(SIDE - 1 - column), row.min(SIDE - 1 - row));
            let n = y * half + x;
            let part = (code[n / 4 % 32] >> (n % 4 * 2) ^ code[(n * 7 + 5) % 32]) & 3;
            if part > 0 {
                linen.cross(column as f32 * cell, row as f32 * cell, cell, 0.24, colors[part as usize]);
            }
        }
    }
    linen
}
