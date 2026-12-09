use register_core::engine::Secret;

use crate::problem::Problem;

/// Letters and digits that cannot be mistaken for one another when read out or copied by hand.
const ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
const GROUPS: usize = 4;
const GROUP_LEN: usize = 4;

/// A passphrase such as `kx7m-p2qd-9hzt-c4wn`: about 79 random bits, which the passphrase's
/// scrypt key derivation makes far too slow to guess.
pub fn generate() -> Result<Secret, Problem> {
    let mut chars = Vec::with_capacity(GROUPS * GROUP_LEN);
    let limit = 256 - 256 % ALPHABET.len();
    while chars.len() < GROUPS * GROUP_LEN {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|_| {
            Problem::new(
                "no-randomness",
                "Register couldn’t make up a passphrase. Try again.",
            )
        })?;
        chars.extend(
            (bytes.iter())
                .filter(|&&b| usize::from(b) < limit)
                .map(|&b| ALPHABET[usize::from(b) % ALPHABET.len()] as char),
        );
    }
    let groups: Vec<String> = (chars[..GROUPS * GROUP_LEN].chunks(GROUP_LEN))
        .map(|group| group.iter().collect())
        .collect();
    Ok(Secret::new(groups.join("-")))
}
