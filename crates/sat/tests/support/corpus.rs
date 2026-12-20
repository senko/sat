//! The deterministic 100 MB test corpus of the throughput test: plain
//! ASCII, SGR 16/256/truecolor runs, multibyte UTF-8 (Latin, Greek,
//! Cyrillic, CJK, emoji), box drawing and long lines that wrap at 200
//! columns. Lines end with "\n", as in a file that `cat` prints.
//!
//! This is a port of the generator of the M1 spike (docs/m1-survey.md,
//! "Corpus"): same seed, same line mix, same bytes. Change the bytes only
//! together with [`VERSION`].

use std::{
    fmt::Write as _,
    io::Write,
    path::{Path, PathBuf},
};

/// The generator version, part of the file name. Raise it when the
/// generator changes its output.
const VERSION: u32 = 1;

/// The size of the corpus: about 100 MB (the last line goes over it).
pub(crate) const SIZE: usize = 100_000_000;

/// The seed of the generator.
const SEED: u64 = 0x05a7_c0de;

/// xorshift64* with a fixed seed.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        let i = usize::try_from(self.below(items.len() as u64)).unwrap_or(0);
        items.get(i).copied().unwrap_or("")
    }
}

const LATIN: &[&str] = &[
    "čaša",
    "ćevapi",
    "šuma",
    "đak",
    "žaba",
    "Ærøskøbing",
    "naïve",
    "façade",
    "Grüße",
    "smörgåsbord",
];
const GREEK_CYR: &[&str] = &[
    "αβγδε",
    "λόγος",
    "Ελλάδα",
    "привет",
    "мир",
    "Здравствуйте",
    "ђурђевак",
];
const CJK: &[&str] = &[
    "中文",
    "日本語",
    "한국어",
    "漢字テスト",
    "終端機",
    "의사소통",
    "東京都",
    "数据",
];
const EMOJI: &[&str] = &["😀", "🎉", "👍🏽", "👨‍👩‍👧", "🇭🇷", "🚀", "✨", "❤️", "🔥", "🐧"];
const ATTRS: [&str; 8] = ["", "1;", "3;", "4;", "1;4;", "7;", "2;", "9;"];

fn word(rng: &mut Rng, out: &mut String) {
    let len = 1 + rng.below(9);
    for _ in 0..len {
        out.push(char::from(b'a' + rng.below(26) as u8));
    }
}

fn ascii_words(rng: &mut Rng, out: &mut String, cols: u64) {
    let start = out.len();
    while (out.len() - start) < cols as usize {
        word(rng, out);
        out.push(if rng.below(12) == 0 { ',' } else { ' ' });
    }
}

fn ascii_rand(rng: &mut Rng, out: &mut String, min: u64, range: u64) {
    let n = min + rng.below(range);
    ascii_words(rng, out, n);
}

fn sgr16(rng: &mut Rng, out: &mut String) {
    for _ in 0..(3 + rng.below(8)) {
        let attr = ATTRS.get(rng.below(8) as usize).copied().unwrap_or("");
        let fg = 30 + rng.below(8) + if rng.below(2) == 0 { 60 } else { 0 };
        let _ = write!(out, "\x1b[{attr}{fg}m");
        if rng.below(4) == 0 {
            let _ = write!(out, "\x1b[{}m", 40 + rng.below(8));
        }
        ascii_rand(rng, out, 5, 20);
        out.push_str("\x1b[0m ");
    }
}

fn sgr256(rng: &mut Rng, out: &mut String) {
    for _ in 0..(3 + rng.below(10)) {
        let _ = write!(out, "\x1b[38;5;{}m", rng.below(256));
        if rng.below(3) == 0 {
            let _ = write!(out, "\x1b[48;5;{}m", rng.below(256));
        }
        ascii_rand(rng, out, 3, 15);
        out.push_str("\x1b[0m");
    }
}

fn truecolor(rng: &mut Rng, out: &mut String) {
    for _ in 0..(3 + rng.below(10)) {
        let (r, g, b) = (rng.below(256), rng.below(256), rng.below(256));
        let _ = write!(out, "\x1b[38;2;{r};{g};{b}m");
        if rng.below(3) == 0 {
            let _ = write!(out, "\x1b[48;2;{b};{r};{g}m");
        }
        ascii_rand(rng, out, 3, 15);
        out.push_str("\x1b[0m");
    }
}

fn box_drawing(rng: &mut Rng, out: &mut String) {
    let w = 4 + rng.below(30) as usize;
    let n = 2 + rng.below(5) as usize;
    let seg = "─".repeat(w);
    match rng.below(4) {
        0 => {
            let _ = write!(out, "┌{}┐", vec![seg; n].join("┬"));
        }
        1 => {
            let _ = write!(out, "├{}┤", vec![seg; n].join("┼"));
        }
        2 => {
            let _ = write!(out, "└{}┘", vec![seg; n].join("┴"));
        }
        _ => {
            out.push('│');
            for _ in 0..n {
                let mut cell = String::new();
                ascii_words(rng, &mut cell, w as u64);
                cell.truncate(w);
                let _ = write!(out, "{cell:w$}│");
            }
        }
    }
}

fn line(rng: &mut Rng, out: &mut String) {
    match rng.below(100) {
        0..30 => ascii_rand(rng, out, 20, 160),
        30..40 => ascii_rand(rng, out, 250, 350),
        40..55 => sgr16(rng, out),
        55..65 => sgr256(rng, out),
        65..75 => truecolor(rng, out),
        75..85 => {
            for _ in 0..(5 + rng.below(25)) {
                let w = if rng.below(2) == 0 {
                    rng.pick(LATIN)
                } else {
                    rng.pick(GREEK_CYR)
                };
                out.push_str(w);
                out.push(' ');
            }
        }
        85..92 => {
            for _ in 0..(5 + rng.below(70)) {
                out.push_str(rng.pick(CJK));
                if rng.below(3) == 0 {
                    out.push(' ');
                }
            }
        }
        92..97 => {
            for _ in 0..(5 + rng.below(30)) {
                out.push_str(rng.pick(EMOJI));
                out.push(' ');
                word(rng, out);
                out.push(' ');
            }
        }
        _ => box_drawing(rng, out),
    }
    out.push('\n');
}

/// Writes about `size` bytes of corpus to `path`.
fn generate(path: &Path, size: usize) -> std::io::Result<()> {
    let mut rng = Rng::new(SEED);
    let mut file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut written = 0;
    let mut buf = String::new();
    while written < size {
        buf.clear();
        line(&mut rng, &mut buf);
        file.write_all(buf.as_bytes())?;
        written += buf.len();
    }
    file.flush()
}

/// The size in bytes of the file that [`generate`] writes for `size`.
fn expected_len(size: usize) -> u64 {
    let mut rng = Rng::new(SEED);
    let mut written = 0;
    let mut buf = String::new();
    while written < size {
        buf.clear();
        line(&mut rng, &mut buf);
        written += buf.len();
    }
    written as u64
}

/// Writes `path` through `write`, which gets a temporary name (`.partial`
/// next to `path`); then renames it. A test that stops half-way leaves no
/// short file under the final name.
pub(crate) fn write_atomic_with(path: &Path, write: impl FnOnce(&Path)) {
    let partial = path.with_extension("partial");
    write(&partial);
    std::fs::rename(&partial, path).expect("move the file into place");
}

/// Writes `bytes` to `path` atomically (see [`write_atomic_with`]).
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) {
    write_atomic_with(path, |partial| {
        std::fs::write(partial, bytes).expect("write the file");
    });
}

/// The corpus file in `dir`: its name carries [`VERSION`] and the size. An
/// existing file is reused when its size is the generated size; otherwise
/// the file is written again (to a temporary name first, so that a test that
/// stops half-way leaves no short file under the final name).
pub(crate) fn ensure(dir: &Path, size: usize) -> PathBuf {
    std::fs::create_dir_all(dir).expect("create the corpus directory");
    let path = dir.join(format!("corpus-v{VERSION}-{size}.txt"));
    let want = expected_len(size);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() == want) {
        return path;
    }
    write_atomic_with(&path, |partial| {
        generate(partial, size).expect("write the corpus");
    });
    path
}
