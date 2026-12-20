use crate::pure::repo_path::RepoPath;

const K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

const START: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

// FIPS 180-4 padding: a 1 bit, zeros up to 56 mod 64, then the bit length.
fn padded(data: &[u8]) -> Vec<u8> {
    let bits = u64::try_from(data.len())
        .unwrap_or_default()
        .wrapping_mul(8);
    let mut out = data.to_vec();
    out.push(0x80);
    while out.len() % 64 != 56 {
        out.push(0);
    }
    out.extend_from_slice(&bits.to_be_bytes());
    out
}

fn schedule(block: &[u8]) -> Vec<u32> {
    let mut words: Vec<u32> = block
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| u32::from_be_bytes(*chunk))
        .collect();
    for at in 16..64_usize {
        let next = {
            let back = |n: usize| words.get(at - n).copied().unwrap_or_default();
            let (near, far) = (back(15), back(2));
            let low = near.rotate_right(7) ^ near.rotate_right(18) ^ (near >> 3);
            let high = far.rotate_right(17) ^ far.rotate_right(19) ^ (far >> 10);
            back(16)
                .wrapping_add(low)
                .wrapping_add(back(7))
                .wrapping_add(high)
        };
        words.push(next);
    }
    words
}

#[expect(
    clippy::many_single_char_names,
    reason = "the working variables a to h of FIPS 180-4"
)]
fn compress(state: [u32; 8], block: &[u8]) -> [u32; 8] {
    let words = schedule(block);
    let [a, b, c, d, e, f, g, h] = state;
    let (a, b, c, d, e, f, g, h) = K.iter().zip(&words).fold(
        (a, b, c, d, e, f, g, h),
        |(a, b, c, d, e, f, g, h), (k, w)| {
            let big1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choose = (e & f) ^ (!e & g);
            let first = h
                .wrapping_add(big1)
                .wrapping_add(choose)
                .wrapping_add(*k)
                .wrapping_add(*w);
            let big0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let second = big0.wrapping_add(majority);
            (
                first.wrapping_add(second),
                a,
                b,
                c,
                d.wrapping_add(first),
                e,
                f,
                g,
            )
        },
    );
    let mut next = [a, b, c, d, e, f, g, h];
    for (word, before) in next.iter_mut().zip(state) {
        *word = word.wrapping_add(before);
    }
    next
}

fn sha256_hex(data: &[u8]) -> String {
    padded(data)
        .as_chunks::<64>()
        .0
        .iter()
        .fold(START, |state, block| compress(state, block))
        .iter()
        .flat_map(|word| word.to_be_bytes())
        .flat_map(|byte| [byte >> 4, byte & 15])
        .filter_map(|nibble| char::from_digit(u32::from(nibble), 16))
        .collect()
}

// GitHub names the part of a pull request's diff that belongs to a file by the SHA-256 of its path.
pub(crate) fn diff_anchor(path: &RepoPath) -> String {
    format!("diff-{}", sha256_hex(path.as_str().as_bytes()))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn the_known_digests_of_fips_180_4_and_the_two_block_edge() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_digest_is_64_lowercase_hex_digits_whatever_the_length(data in proptest::collection::vec(any::<u8>(), 0..200)) {
            let hex = sha256_hex(&data);
            prop_assert_eq!(hex.len(), 64);
            prop_assert!(hex.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')));
        }

        #[test]
        fn one_changed_byte_changes_the_digest(data in proptest::collection::vec(any::<u8>(), 1..200), at in any::<usize>()) {
            let mut other = data.clone();
            let index = at % other.len();
            if let Some(byte) = other.get_mut(index) {
                *byte ^= 1;
            }
            prop_assert_ne!(sha256_hex(&data), sha256_hex(&other));
        }
    }

    #[test]
    fn an_anchor_is_diff_and_the_digest_of_the_path() {
        let path = RepoPath::parse("src/a.rs").expect("a repo path");
        assert_eq!(
            diff_anchor(&path),
            format!("diff-{}", sha256_hex(b"src/a.rs"))
        );
    }
}
