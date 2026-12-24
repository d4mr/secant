//! A small deterministic random number generator for the property tests.
//! Public (but hidden) so integration tests and benches share it.

/// xorshift64*: fast, seedable, good enough to drive random edits.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A number in `0..n` (0 when `n` is 0).
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next_u64() % n as u64) as usize }
    }

    pub fn chance(&mut self, one_in: usize) -> bool {
        self.below(one_in) == 0
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    /// Random text drawn from a mix that exercises editors: ASCII, tabs,
    /// newlines (LF and CRLF), multi-byte and astral characters, combining
    /// marks and wide characters.
    pub fn text(&mut self, max_len: usize) -> String {
        const PIECES: &[&str] = &[
            "a", "b", "z", " ", "  ", "\t", "\n", "\n", "\r\n", "fn", "{", "}", "(", ")", "\"", "//", "é", "ß", "日本",
            "😀", "e\u{301}", "\u{200d}", "x", "_", "1", "0x1F", "'", "/*", "*/", "#", "\u{b}", "\u{c}", "\u{85}", "\u{2028}", "\u{2029}",
        ];
        let n = self.below(max_len + 1);
        let mut out = String::new();
        while out.len() < n {
            let piece: &str = PIECES[self.below(PIECES.len())];
            out.push_str(piece);
        }
        out
    }
}
