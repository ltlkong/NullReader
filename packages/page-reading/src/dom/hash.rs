//! Cheap, deterministic hashing of short label sequences (tag paths, slot keys).

/// Starting value of a sequence hash.
pub const SEED: u64 = 0x9E37_79B9_7F4A_7C15;

/// Extend the sequence hash `h` by one element `x` (splitmix64 finalizer).
pub fn mix(h: u64, x: u64) -> u64 {
    let mut z = h ^ x
        .wrapping_add(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(h << 6)
        .wrapping_add(h >> 2);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(test)]
#[path = "../../tests/unit/dom/hash.rs"]
mod tests;
