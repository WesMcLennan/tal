//! SHA-256: a short fingerprint for a file of any size.
//!
//! The manifests say exactly which file went in and which came out. A name
//! is not enough for that, because files get replaced. A SHA-256 fingerprint
//! is: change one letter of the file and a completely different one comes
//! out. `shasum -a 256 <file>` prints the same fingerprint, so anyone can
//! check ours.
//!
//! The recipe is a public standard (FIPS 180-4, by the American standards
//! institute NIST). This is written from that text. In short: the file is
//! cut into blocks of 64 bytes, and each block is stirred 64 times into
//! eight running numbers. What those eight numbers hold at the end is the
//! fingerprint.

/// The eight numbers the stirring starts from (fixed by the standard).
const START: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

/// One extra number for each of the 64 rounds (fixed by the standard).
const ROUND: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Works out a fingerprint from data handed over piece by piece.
pub struct Sha256 {
    state: [u32; 8],
    /// Bytes waiting until there are 64 of them.
    waiting: [u8; 64],
    waiting_len: usize,
    total_bytes: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Sha256::new()
    }
}

impl Sha256 {
    pub fn new() -> Sha256 {
        Sha256 { state: START, waiting: [0; 64], waiting_len: 0, total_bytes: 0 }
    }

    /// Adds more data. How it is cut into pieces makes no difference.
    pub fn update(&mut self, mut data: &[u8]) {
        self.total_bytes += data.len() as u64;
        while !data.is_empty() {
            let take = data.len().min(64 - self.waiting_len);
            let (now, later) = data.split_at(take);
            self.waiting[self.waiting_len..self.waiting_len + take].copy_from_slice(now);
            self.waiting_len += take;
            data = later;
            if self.waiting_len == 64 {
                stir(&mut self.state, &self.waiting);
                self.waiting_len = 0;
            }
        }
    }

    /// The fingerprint of everything so far, as 64 hexadecimal digits.
    pub fn finish(mut self) -> String {
        // The standard ends the data with a single 1 bit, zeros up to 8
        // bytes before the end of a block, and the length in bits.
        let bits = self.total_bytes.wrapping_mul(8);
        self.update(&[0x80]);
        while self.waiting_len != 56 {
            self.update(&[0]);
        }
        self.update(&bits.to_be_bytes());
        self.state.iter().map(|word| format!("{word:08x}")).collect()
    }
}

/// Stirs one block of 64 bytes into the state.
fn stir(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for (word, bytes) in w.iter_mut().zip(block.chunks_exact(4)) {
        *word = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let choose = (e & f) ^ (!e & g);
        let t1 = h.wrapping_add(s1).wrapping_add(choose).wrapping_add(ROUND[i]).wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let majority = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(majority);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    for (total, part) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *total = total.wrapping_add(part);
    }
}

/// The fingerprint of data that is already in memory.
pub fn sha256(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_published_examples() {
        // Examples NIST publishes with the standard.
        for (data, expected) in [
            ("", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
            ("abc", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
            (
                "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
                "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            ),
        ] {
            assert_eq!(sha256(data.as_bytes()), expected);
        }
        let million = vec![b'a'; 1_000_000];
        assert_eq!(sha256(&million), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    }

    #[test]
    fn cutting_the_data_differently_changes_nothing() {
        // The method works on blocks of 64 bytes and puts 9 bytes of its own at
        // the end, so these lengths are the ones where mistakes would show. The
        // expected values come from Python's hashlib.
        let data: Vec<u8> = (0..1000u32).map(|i| (i * 7 % 251) as u8).collect();
        for (length, expected) in [
            (55, "8af594de0e003fdee5c8bb088216c824349b4137070f559574f4a4bddd27b714"),
            (56, "db81bc2bfd43620591df192139062da77d4c376f1888ea3d2190bd07c8d901f9"),
            (63, "bd535b38bf0d0d1a09d370b7e34b2696cea3767801a45d5611a4aaa6954e8527"),
            (64, "292be91abe8c0909fe3d26575af5755eee74d23816dc68c3ba41765136967654"),
            (65, "ba65aedf7884642499a59ae124894611d986cf429e69f569488048af3a99e25a"),
            (119, "d367ab298e74477421127b0b448667c37c006c636f5738f081c39388756e5fad"),
            (120, "be7beb9c82089eb08da8fe6eb30c13b9d56869014e228a8c3eb0fdfe832efab2"),
            (128, "cb5311e1d7aa8e11d6af7081f3ffc3e4efa008c7483a1a791fe170bf37546ba7"),
            (1000, "59425e4412e296fc74736673ce067027f384203f59c0d2c3e6be7b13347b3ffc"),
        ] {
            for size in [1, 3, 55, 56, 63, 64, 65, 200, 999, 1000] {
                let mut hasher = Sha256::new();
                for piece in data[..length].chunks(size) {
                    hasher.update(piece);
                }
                assert_eq!(hasher.finish(), expected, "{length} bytes in pieces of {size}");
            }
        }
    }
}
