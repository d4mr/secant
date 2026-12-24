//! `SumVec`: a vector of counts with fast prefix sums and splicing.
//!
//! The display map keeps one count per buffer line (how many display rows
//! the line takes). It needs "which line holds row R", "which row does line
//! L start at" and "replace lines a..b with these counts", all on a million
//! lines, all well under a millisecond. A two-level structure does that with
//! no unsafe code and no tree rotations: the values live in chunks of at most
//! `CHUNK` entries, each chunk caches its total, and a query walks chunk
//! totals before walking one chunk.

const CHUNK: usize = 1024;

#[derive(Clone, Debug, Default)]
struct Chunk {
    values: Vec<u32>,
    total: u64,
}

impl Chunk {
    fn new(values: Vec<u32>) -> Chunk {
        let total = values.iter().map(|&v| v as u64).sum();
        Chunk { values, total }
    }
}

/// A sequence of `u32` with O(len / CHUNK + CHUNK) prefix sums, lookups by
/// running total, point updates and splices.
#[derive(Clone, Debug, Default)]
pub struct SumVec {
    chunks: Vec<Chunk>,
    len: usize,
    total: u64,
}

impl SumVec {
    pub fn new() -> SumVec {
        SumVec::default()
    }

    /// `len` copies of `value`.
    pub fn filled(len: usize, value: u32) -> SumVec {
        let mut out = SumVec::new();
        out.extend(std::iter::repeat_n(value, len));
        out
    }

    pub fn from_values(values: impl IntoIterator<Item = u32>) -> SumVec {
        let mut out = SumVec::new();
        out.extend(values);
        out
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The sum of every value.
    pub fn total(&self) -> u64 {
        self.total
    }

    /// Append values at the end.
    pub fn extend(&mut self, values: impl IntoIterator<Item = u32>) {
        for value in values {
            match self.chunks.last_mut() {
                Some(chunk) if chunk.values.len() < CHUNK => {
                    chunk.values.push(value);
                    chunk.total += value as u64;
                }
                _ => self.chunks.push(Chunk::new(vec![value])),
            }
            self.len += 1;
            self.total += value as u64;
        }
    }

    /// Which chunk holds index `i`, and where in it. `i == len` is the end.
    fn locate(&self, mut i: usize) -> (usize, usize) {
        for (c, chunk) in self.chunks.iter().enumerate() {
            if i < chunk.values.len() {
                return (c, i);
            }
            i -= chunk.values.len();
        }
        (self.chunks.len(), 0)
    }

    /// The value at `i`, or `None` past the end.
    pub fn get(&self, i: usize) -> Option<u32> {
        let (c, j) = self.locate(i);
        self.chunks.get(c).map(|chunk| chunk.values[j])
    }

    /// Replace the value at `i`. Out of range is ignored.
    pub fn set(&mut self, i: usize, value: u32) {
        let (c, j) = self.locate(i);
        if let Some(chunk) = self.chunks.get_mut(c) {
            let old = chunk.values[j];
            chunk.values[j] = value;
            chunk.total = chunk.total - old as u64 + value as u64;
            self.total = self.total - old as u64 + value as u64;
        }
    }

    /// The sum of values `0..i` (`i` is clamped to `len`).
    pub fn prefix(&self, i: usize) -> u64 {
        let mut i = i.min(self.len);
        let mut sum = 0;
        for chunk in &self.chunks {
            if i >= chunk.values.len() {
                sum += chunk.total;
                i -= chunk.values.len();
            } else {
                sum += chunk.values[..i].iter().map(|&v| v as u64).sum::<u64>();
                break;
            }
        }
        sum
    }

    /// The index whose span of the running total contains `target`, and how
    /// far into that span `target` is: `(i, target - prefix(i))` with
    /// `prefix(i) <= target < prefix(i + 1)`. Zero values never contain
    /// anything. Past the total: `None`.
    pub fn find(&self, target: u64) -> Option<(usize, u64)> {
        if target >= self.total {
            return None;
        }
        let mut rest = target;
        let mut base = 0;
        for chunk in &self.chunks {
            if rest >= chunk.total {
                rest -= chunk.total;
                base += chunk.values.len();
                continue;
            }
            for (j, &v) in chunk.values.iter().enumerate() {
                if rest < v as u64 {
                    return Some((base + j, rest));
                }
                rest -= v as u64;
            }
        }
        None
    }

    /// Replace `range` with `values`, like `Vec::splice`. The range is
    /// clamped to the vector.
    pub fn splice(&mut self, range: std::ops::Range<usize>, values: impl IntoIterator<Item = u32>) {
        let start = range.start.min(self.len);
        let end = range.end.clamp(start, self.len);
        let values: Vec<u32> = values.into_iter().collect();
        if self.chunks.is_empty() {
            self.extend(values);
            return;
        }
        // Gather the chunks the range touches into one vector, edit it, and
        // re-chunk it. Touched chunks are at most (end - start) / CHUNK + 2.
        let tail = self.chunks.len() - 1;
        let c0 = self.locate(start).0.min(tail);
        let last = if end >= self.len { tail } else { self.locate(end).0.min(tail) };
        let mut merged: Vec<u32> = Vec::new();
        for chunk in &self.chunks[c0..=last] {
            merged.extend_from_slice(&chunk.values);
        }
        let first_base: usize = self.chunks[..c0].iter().map(|c| c.values.len()).sum();
        let a = start - first_base;
        let b = end - first_base;
        let removed: u64 = merged[a..b].iter().map(|&v| v as u64).sum();
        let added: u64 = values.iter().map(|&v| v as u64).sum();
        self.len = self.len - (b - a) + values.len();
        self.total = self.total - removed + added;
        merged.splice(a..b, values);
        let rebuilt: Vec<Chunk> = if merged.is_empty() {
            Vec::new()
        } else {
            let per = merged.len().div_ceil(merged.len().div_ceil(CHUNK));
            merged.chunks(per.max(1)).map(|part| Chunk::new(part.to_vec())).collect()
        };
        self.chunks.splice(c0..=last, rebuilt);
    }

    /// Every value, in order. For tests.
    pub fn to_vec(&self) -> Vec<u32> {
        self.chunks.iter().flat_map(|c| c.values.iter().copied()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splice_and_query_match_a_vec() {
        let mut rng = crate::testing::Rng::new(7);
        let mut model: Vec<u32> = Vec::new();
        let mut sv = SumVec::new();
        for _ in 0..3000 {
            let len = model.len();
            let a = rng.below(len + 1);
            let b = a + rng.below(len - a + 1).min(rng.below(3000) + 1);
            let b = b.min(len);
            let big = rng.below(10) == 0;
            let n = rng.below(if big { 2500 } else { 5 });
            let values: Vec<u32> = (0..n).map(|_| rng.below(4) as u32).collect();
            model.splice(a..b, values.iter().copied());
            sv.splice(a..b, values);
            assert_eq!(sv.len(), model.len());
            assert_eq!(sv.total(), model.iter().map(|&v| v as u64).sum::<u64>());
            let i = rng.below(model.len() + 1);
            assert_eq!(sv.prefix(i), model[..i].iter().map(|&v| v as u64).sum::<u64>());
            if !model.is_empty() {
                let t = rng.below(sv.total() as usize + 1) as u64;
                let mut acc = 0u64;
                let mut want = None;
                for (k, &v) in model.iter().enumerate() {
                    if t < acc + v as u64 {
                        want = Some((k, t - acc));
                        break;
                    }
                    acc += v as u64;
                }
                assert_eq!(sv.find(t), want);
                let k = rng.below(model.len());
                assert_eq!(sv.get(k), Some(model[k]));
            }
        }
        assert_eq!(sv.to_vec(), model);
    }
}
