//! Chance that depends only on where it is asked.

/// Mixes some numbers into one that looks random. The same numbers always give the same one, on every computer.
pub(crate) fn hash(parts: &[u64]) -> u64 {
    parts.iter().fold(0x243F_6A88_85A3_08D3, |h, part| {
        let mut x = (h ^ part).wrapping_add(0x9E37_79B9_7F4A_7C15);
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        x ^ (x >> 31)
    })
}

/// From 0 up to, but without, 1.
pub(crate) fn random(parts: &[u64]) -> f32 {
    (hash(parts) >> 40) as f32 / 16_777_216.0
}

/// Chance for one module, in one section of the song.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Dice {
    /// The seed for all, the slot, the seed of the module, and the section.
    pub of: [u64; 4],
}

impl Dice {
    fn parts(self, parts: [i64; 3]) -> [u64; 7] {
        std::array::from_fn(|i| if i < 4 { self.of[i] } else { parts[i - 4].cast_unsigned() })
    }

    /// From 0 up to, but without, 1.
    pub fn roll(self, parts: [i64; 3]) -> f32 {
        random(&self.parts(parts))
    }

    pub fn bits(self, parts: [i64; 3]) -> u64 {
        hash(&self.parts(parts))
    }

    /// From −1 to 1.
    pub fn both(self, parts: [i64; 3]) -> f32 {
        2.0 * self.roll(parts) - 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spreads_evenly_and_neighbours_have_nothing_in_common() {
        let mut counts = [0; 10];
        let mut together = 0.0;
        for n in 0..10_000 {
            let [a, b] = [random(&[1, 2, n]), random(&[1, 2, n + 1])];
            assert!((0.0..1.0).contains(&a));
            counts[(a * 10.0) as usize] += 1;
            together += (a - 0.5) * (b - 0.5);
        }
        assert!(counts.iter().all(|c| (880..1120).contains(c)), "{counts:?}");
        assert!(together.abs() / 10_000.0 < 0.003);
        assert_eq!(hash(&[1, 2, 3]), hash(&[1, 2, 3]));
        assert_ne!(hash(&[1, 2, 3]), hash(&[1, 3, 2]));
    }
}
