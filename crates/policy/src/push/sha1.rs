//! SHA-1 (FIPS 180-4), as the checksum at the end of a pack.
//!
//! Written here because it guards nothing: whoever writes a pack also writes its checksum. The
//! crate for it brings seven more, with `unsafe`, into the one crate that has none.

/// One checksum in the making.
#[derive(Debug)]
pub(super) struct Sha1 {
    state: [u32; 5],
    /// What is left behind the last whole block.
    rest: Vec<u8>,
    length: u64,
}

impl Sha1 {
    pub(super) fn new() -> Self {
        Self {
            state: [
                0x6745_2301,
                0xefcd_ab89,
                0x98ba_dcfe,
                0x1032_5476,
                0xc3d2_e1f0,
            ],
            rest: Vec::new(),
            length: 0,
        }
    }

    pub(super) fn add(&mut self, bytes: &[u8]) {
        self.length += bytes.len() as u64;
        self.rest.extend_from_slice(bytes);
        let (blocks, rest) = self.rest.as_chunks();
        for block in blocks {
            add_block(&mut self.state, block);
        }
        self.rest = rest.to_vec();
    }

    pub(super) fn finish(mut self) -> [u8; 20] {
        let bits = self.length * 8;
        self.add(&[0x80]);
        let zeros = (56 + 64 - self.rest.len()) % 64;
        self.add(&vec![0; zeros]);
        self.add(&bits.to_be_bytes());
        let mut sum = [0; 20];
        for (bytes, word) in sum.as_chunks_mut().0.iter_mut().zip(self.state) {
            *bytes = word.to_be_bytes();
        }
        sum
    }
}

fn add_block(state: &mut [u32; 5], block: &[u8; 64]) {
    let mut words = [0; 16];
    for (word, bytes) in words.iter_mut().zip(block.as_chunks().0) {
        *word = u32::from_be_bytes(*bytes);
    }
    let [mut a, mut b, mut c, mut d, mut e] = *state;
    for round in 0..80 {
        let (mixed, constant) = match round / 20 {
            0 => (d ^ (b & (c ^ d)), 0x5a82_7999),
            1 => (b ^ c ^ d, 0x6ed9_eba1),
            // No bit is set on both sides, so this is the majority of the three.
            2 => ((b & c).wrapping_add(d & (b ^ c)), 0x8f1b_bcdc_u32),
            _ => (b ^ c ^ d, 0xca62_c1d6),
        };
        let next = [mixed, e, constant, words[0]];
        let next = next.into_iter().fold(a.rotate_left(5), u32::wrapping_add);
        (a, b, c, d, e) = (next, a, b.rotate_left(30), c, d);
        let word: u32 = words[0] ^ words[2] ^ words[8] ^ words[13];
        words.rotate_left(1);
        words[15] = word.rotate_left(1);
    }
    for (sum, word) in state.iter_mut().zip([a, b, c, d, e]) {
        *sum = sum.wrapping_add(word);
    }
}

#[cfg(test)]
mod tests {
    use super::Sha1;

    fn sum(pieces: &[&[u8]]) -> String {
        let mut sha1 = Sha1::new();
        for piece in pieces {
            sha1.add(piece);
        }
        let sum = sha1.finish();
        sum.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// The examples that NIST gives for FIPS 180, and the empty message.
    #[test]
    fn cp01_checksum_differs_from_the_standard() {
        let two_blocks = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        assert_eq!(sum(&[]), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(sum(&[b"abc"]), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(
            sum(&[two_blocks]),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
        assert_eq!(
            sum(&[&[b'a'; 1000][..]; 1000]),
            "34aa973cd4c4daa4f61eeb2bdbad27316534016f"
        );
    }
}
