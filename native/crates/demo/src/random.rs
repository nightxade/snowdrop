//! A repeatable random source (mulberry32).

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

#[derive(Clone, Debug)]
pub struct Random(u32);

impl Random {
    pub fn new(seed: u32) -> Self {
        Self(seed)
    }

    fn draw(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let mut t = self.0;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        t ^ (t >> 14)
    }

    /// From 0 up to, not including, 1.
    pub fn unit(&mut self) -> f64 {
        f64::from(self.draw()) / 4_294_967_296.0
    }

    /// From 0 up to, not including, `n`.
    fn below(&mut self, n: u32) -> u32 {
        let scaled = u64::from(self.draw()) * u64::from(n);
        u32::try_from(scaled >> 32).unwrap_or_default()
    }

    /// From `min` up to and including `max`.
    pub fn int(&mut self, min: i64, max: i64) -> i64 {
        let n = u32::try_from(max - min + 1).unwrap_or(1);
        min + i64::from(self.below(n))
    }

    pub fn chance(&mut self, p: f64) -> bool {
        self.unit() < p
    }

    fn index(&mut self, len: usize) -> usize {
        self.below(u32::try_from(len).unwrap_or(u32::MAX)) as usize
    }

    /// One of `items`, of which there must be some.
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.index(items.len())]
    }

    pub fn shuffle<T: Clone>(&mut self, items: &[T]) -> Vec<T> {
        let mut out = items.to_vec();
        for i in (1..out.len()).rev() {
            let j = self.index(i + 1);
            out.swap(i, j);
        }
        out
    }

    /// `n` different ones, or all if there are fewer.
    pub fn sample<T: Clone>(&mut self, items: &[T], n: usize) -> Vec<T> {
        let mut out = self.shuffle(items);
        out.truncate(n);
        out
    }

    /// Shaped like a version 4 UUID.
    pub fn uuid(&mut self) -> String {
        let mut digits: Vec<u32> = (0..32).map(|_| self.below(16)).collect();
        digits[12] = 4;
        digits[16] = self.below(16) & 3 | 8;
        let mut out = String::with_capacity(36);
        for (i, digit) in digits.into_iter().enumerate() {
            if matches!(i, 8 | 12 | 16 | 20) {
                out.push('-');
            }
            out.extend(char::from_digit(digit, 16));
        }
        out
    }

    /// `n` random bytes in base64: a group's id is 32 of them.
    pub fn base64(&mut self, n: usize) -> String {
        let bytes: Vec<u8> = (0..n)
            .map(|_| u8::try_from(self.below(256)).unwrap_or_default())
            .collect();
        STANDARD.encode(bytes)
    }
}
