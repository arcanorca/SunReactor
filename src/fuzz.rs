//! Seeded hostile input for the parser tests: deterministic, so a failure
//! reproduces, and bounded, so it stays in the normal test run.

pub(crate) struct Rng(pub(crate) u64);

impl Rng {
    pub(crate) fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    pub(crate) fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    pub(crate) fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.next() as u8).collect()
    }
}

/// Pieces the parsers look for, to be dropped where they are not expected.
const TOKENS: &[&str] = &[
    "",
    " ",
    "   ",
    "\n",
    "\r\n",
    "\t",
    "\0",
    ":",
    ",",
    "=",
    "-",
    "é",
    "\u{fffd}",
    "💡",
    "0",
    "-1",
    "255",
    "65535",
    "65536",
    "18446744073709551616",
    "Display ",
    "Invalid display",
    "Busy display",
    "I2C bus: ",
    "DRM connector: ",
    "Monitor: ",
    "VCP ",
    "10 ",
    "C ",
    "ERR",
    "current value =",
    "max value =",
    "Feature: ",
    "/dev/i2c-",
    "EACCES(13)",
    "ENOENT(2)",
    "backlight",
    "ID=",
    "\"",
    "{",
    "}",
    "[",
    "]",
    "null",
];

fn boundary(rng: &mut Rng, text: &str) -> usize {
    let mut at = rng.below(text.len() + 1);
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn mutate(rng: &mut Rng, text: &mut String, samples: &[&str]) {
    let at = boundary(rng, text);
    match rng.below(6) {
        0 => text.truncate(at),
        1 => text.insert_str(at, TOKENS[rng.below(TOKENS.len())]),
        2 => {
            let end = at + boundary(rng, &text[at..]).min(12);
            if text.is_char_boundary(end) {
                text.replace_range(at..end, TOKENS[rng.below(TOKENS.len())]);
            }
        }
        3 => {
            let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
            if !lines.is_empty() {
                let from = rng.below(lines.len());
                if rng.below(2) == 0 {
                    lines.remove(from);
                } else {
                    let line = lines[from];
                    lines.insert(rng.below(lines.len()), line);
                }
                *text = lines.concat();
            }
        }
        4 => {
            let other = samples[rng.below(samples.len())];
            let from = boundary(rng, other);
            text.insert_str(at, &other[from..]);
        }
        _ => {
            let len = rng.below(16);
            text.insert_str(at, &String::from_utf8_lossy(&rng.bytes(len)));
        }
    }
}

/// Runs `check` on every sample, then on `rounds` damaged copies of them.
pub(crate) fn hostile_texts(samples: &[&str], rounds: usize, mut check: impl FnMut(&str)) {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for sample in samples {
        check(sample);
    }
    for _ in 0..rounds {
        let mut text = samples[rng.below(samples.len())].to_owned();
        for _ in 0..=rng.below(5) {
            mutate(&mut rng, &mut text, samples);
        }
        // Spliced copies of copies would otherwise grow without bound.
        let mut end = text.len().min(16 * 1024);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        check(&text[..end]);
    }
}
