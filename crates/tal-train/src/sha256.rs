//! SHA-256: a checksum that names a file. If two files have the same one,
//! they are the same file.
//!
//! `tal-data` writes the SHA-256 of a finished data file into its manifest,
//! and the trainer works it out again to be sure that it got that very file.
//! The method is a public standard (FIPS 180-4); this is written from its
//! text. The shorter checksum used elsewhere in the trainer (FNV-1a) finds
//! accidents just as well, but it is not what the manifest holds.

/// The 64 round numbers and the 8 starting numbers of the standard. They are
/// defined as the first 32 bits after the point of the cube roots, or square
/// roots, of the first prime numbers. Working them out leaves no long table
/// in which a digit could be mistyped.
const ROUNDS: [u32; 64] = root_digits::<64>(3);
const START: [u32; 8] = root_digits::<8>(2);

const fn root_digits<const N: usize>(degree: u32) -> [u32; N] {
    let mut found = [0; N];
    let (mut count, mut number) = (0, 2u128);
    while count < N {
        if is_prime(number) {
            // The largest x with x^degree <= number * 2^(32 * degree) is the
            // root times 2^32, without its fraction. Cutting it down to 32
            // bits leaves the first 32 bits after the point.
            let target = number << (32 * degree);
            let (mut low, mut high) = (0u128, 1u128 << 36);
            while high - low > 1 {
                let middle = (low + high) / 2;
                if middle.pow(degree) <= target {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            found[count] = low as u32;
            count += 1;
        }
        number += 1;
    }
    found
}

const fn is_prime(number: u128) -> bool {
    let mut divisor = 2;
    while divisor * divisor <= number {
        if number.is_multiple_of(divisor) {
            return false;
        }
        divisor += 1;
    }
    true
}

/// A SHA-256 being worked out from data that arrives in portions.
pub struct Sha256 {
    state: [u32; 8],
    /// The last bytes, until there are 64 of them. The method works on blocks
    /// of that size.
    waiting: Vec<u8>,
    bytes: u64,
}

impl Sha256 {
    pub fn new() -> Sha256 {
        Sha256 { state: START, waiting: Vec::with_capacity(64), bytes: 0 }
    }

    pub fn add(&mut self, mut bytes: &[u8]) {
        self.bytes += bytes.len() as u64;
        if !self.waiting.is_empty() {
            let (now, later) = bytes.split_at(bytes.len().min(64 - self.waiting.len()));
            self.waiting.extend_from_slice(now);
            bytes = later;
            if self.waiting.len() < 64 {
                return;
            }
            let (blocks, _) = self.waiting.as_chunks::<64>();
            mix(&mut self.state, &blocks[0]);
            self.waiting.clear();
        }
        let (blocks, rest) = bytes.as_chunks::<64>();
        for block in blocks {
            mix(&mut self.state, block);
        }
        self.waiting.extend_from_slice(rest);
    }

    /// The finished checksum, as the usual 64 letters and digits.
    pub fn finish(mut self) -> String {
        // The standard asks for a single bit 1, then zeros, and at the very
        // end of a block the length of the data in bits.
        let bits = self.bytes * 8;
        let mut ending = vec![0x80u8];
        while !(self.waiting.len() + ending.len() + 8).is_multiple_of(64) {
            ending.push(0);
        }
        ending.extend_from_slice(&bits.to_be_bytes());
        self.add(&ending);
        self.state.iter().map(|word| format!("{word:08x}")).collect()
    }
}

impl Default for Sha256 {
    fn default() -> Self {
        Sha256::new()
    }
}

/// Works one block of 64 bytes into the state (section 6.2.2 of the standard,
/// which also uses these letters).
fn mix(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut words = [0u32; 64];
    let (given, _) = block.as_chunks::<4>();
    for (word, bytes) in words.iter_mut().zip(given) {
        *word = u32::from_be_bytes(*bytes);
    }
    for t in 16..64 {
        let (x, y) = (words[t - 15], words[t - 2]);
        let s0 = x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3);
        let s1 = y.rotate_right(17) ^ y.rotate_right(19) ^ (y >> 10);
        words[t] = words[t - 16].wrapping_add(s0).wrapping_add(words[t - 7]).wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for (word, round) in words.iter().zip(&ROUNDS) {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let choice = (e & f) ^ (!e & g);
        let t1 = h.wrapping_add(s1).wrapping_add(choice).wrapping_add(*round).wrapping_add(*word);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let majority = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(majority);
        (h, g, f, e, d, c, b, a) = (g, f, e, d.wrapping_add(t1), c, b, a, t1.wrapping_add(t2));
    }
    for (old, new) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *old = old.wrapping_add(new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha256(bytes: &[u8]) -> String {
        let mut sum = Sha256::new();
        sum.add(bytes);
        sum.finish()
    }

    #[test]
    fn the_constants_are_the_ones_in_the_standard() {
        assert_eq!(START[..3], [0x6a09_e667, 0xbb67_ae85, 0x3c6e_f372]);
        assert_eq!(START[7], 0x5be0_cd19);
        assert_eq!(ROUNDS[..3], [0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf]);
        assert_eq!(ROUNDS[63], 0xc671_78f2);
    }

    #[test]
    fn known_texts_give_their_published_checksums() {
        // From the examples published with the standard.
        assert_eq!(sha256(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(
            sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(
            sha256(&[b'a'; 1_000_000]),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn it_does_not_matter_how_the_data_is_cut_into_portions() {
        let bytes: Vec<u8> = (0..1000u32).map(|i| (i * 7 % 251) as u8).collect();
        for length in [0, 1, 55, 56, 63, 64, 65, 119, 120, 128, 1000] {
            let whole = sha256(&bytes[..length]);
            for portion in [1, 3, 63, 64, 65, 200] {
                let mut sum = Sha256::new();
                bytes[..length].chunks(portion).for_each(|part| sum.add(part));
                assert_eq!(sum.finish(), whole, "{length} bytes in portions of {portion}");
            }
        }
    }
}
