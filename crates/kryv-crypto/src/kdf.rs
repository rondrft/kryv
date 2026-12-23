use std::time::{Duration, Instant};

use argon2::{Algorithm, Argon2, Block, Params, Version};
use secrecy::{ExposeSecret, SecretString};
use zeroize::Zeroizing;

use crate::random::{KEY_LEN, Key, random_bytes, try_key};
use crate::{Error, Result};

const MIN_MEMORY_KIB: u32 = 64 * 1024;
const MIN_PASSES: u32 = 3;
const MIN_LANES: u32 = 1;

/// Calibration stops here so a vault created on a large machine still opens on a modest one.
const CALIBRATION_MAX_MEMORY_KIB: u32 = 256 * 1024;

// A vault file is untrusted input: without a ceiling it could demand unbounded memory or time.
const MAX_MEMORY_KIB: u32 = 1024 * 1024;
const MAX_PASSES: u32 = 64;
const MAX_LANES: u32 = 4;

const SALT_LEN: usize = 16;
const FORMAT_VERSION: u8 = 1;
const ENCODED_LEN: usize = 2 + 3 * 4 + SALT_LEN;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cost {
    memory_kib: u32,
    passes: u32,
    lanes: u32,
}

impl Cost {
    const FLOOR: Self = Self {
        memory_kib: MIN_MEMORY_KIB,
        passes: MIN_PASSES,
        lanes: MIN_LANES,
    };

    fn is_acceptable(self) -> bool {
        (MIN_MEMORY_KIB..=MAX_MEMORY_KIB).contains(&self.memory_kib)
            && (MIN_PASSES..=MAX_PASSES).contains(&self.passes)
            && (MIN_LANES..=MAX_LANES).contains(&self.lanes)
    }
}

/// Argon2id cost and salt. Not secret; stored next to the key they protect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KdfParams {
    cost: Cost,
    salt: [u8; SALT_LEN],
}

impl KdfParams {
    /// The weakest accepted cost (64 MiB, 3 passes, 1 thread) with a fresh salt.
    pub fn floor() -> Result<Self> {
        Self::with_fresh_salt(Cost::FLOOR)
    }

    /// Picks a cost that takes about `target` on this machine, never below the floor, with a
    /// fresh salt. Blocks for about as long as `target`.
    pub fn calibrate(target: Duration) -> Result<Self> {
        let password = SecretString::from("calibration");
        let cost = calibrate_with(target, |cost| {
            let start = Instant::now();
            derive(&password, cost, &[0; SALT_LEN])?;
            Ok(start.elapsed())
        })?;
        Self::with_fresh_salt(cost)
    }

    /// The same cost with another salt.
    pub fn with_new_salt(&self) -> Result<Self> {
        Self::with_fresh_salt(self.cost)
    }

    fn with_fresh_salt(cost: Cost) -> Result<Self> {
        Ok(Self {
            cost,
            salt: random_bytes()?,
        })
    }

    /// Encodes the parameters for storage.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(ENCODED_LEN);
        // The zero is reserved for flagging extra key inputs, such as a Secret Key.
        bytes.extend_from_slice(&[FORMAT_VERSION, 0]);
        for value in [self.cost.memory_kib, self.cost.passes, self.cost.lanes] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(&self.salt);
        bytes
    }

    /// Decodes stored parameters, rejecting unknown versions and out-of-range costs.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let bytes: &[u8; ENCODED_LEN] = bytes.try_into().map_err(|_| Error::InvalidKdfParams)?;
        if bytes[..2] != [FORMAT_VERSION, 0] {
            return Err(Error::InvalidKdfParams);
        }
        let int = |at: usize| {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        let cost = Cost {
            memory_kib: int(2),
            passes: int(6),
            lanes: int(10),
        };
        if !cost.is_acceptable() {
            return Err(Error::InvalidKdfParams);
        }
        let mut salt = [0; SALT_LEN];
        salt.copy_from_slice(&bytes[14..]);
        Ok(Self { cost, salt })
    }

    /// Whether [`calibrate`](Self::calibrate) could have chosen this memory. A server cannot ask for
    /// more, although a file can.
    pub(crate) fn is_usual(&self) -> bool {
        self.cost.memory_kib <= CALIBRATION_MAX_MEMORY_KIB
    }

    pub(crate) fn derive_kek(&self, password: &SecretString) -> Result<Key> {
        derive(password, self.cost, &self.salt)
    }
}

fn calibrate_with(
    target: Duration,
    mut measure: impl FnMut(Cost) -> Result<Duration>,
) -> Result<Cost> {
    let mut cost = Cost::FLOOR;
    let mut elapsed = measure(cost)?;
    while cost.memory_kib < CALIBRATION_MAX_MEMORY_KIB && elapsed * 2 <= target {
        cost.memory_kib *= 2;
        elapsed = measure(cost)?;
    }
    let per_pass = (elapsed / cost.passes).as_nanos().max(1);
    let passes = target.as_nanos() / per_pass;
    cost.passes = u32::try_from(passes)
        .unwrap_or(MAX_PASSES)
        .clamp(MIN_PASSES, MAX_PASSES);
    Ok(cost)
}

fn derive(password: &SecretString, cost: Cost, salt: &[u8; SALT_LEN]) -> Result<Key> {
    let params = Params::new(cost.memory_kib, cost.passes, cost.lanes, Some(KEY_LEN))
        .map_err(|_| Error::InvalidKdfParams)?;
    let mut blocks = Vec::new();
    blocks
        .try_reserve_exact(params.block_count())
        .map_err(|_| Error::KeyDerivation)?;
    blocks.resize(params.block_count(), Block::new());
    let mut blocks = Zeroizing::new(blocks);
    try_key(|key| {
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into_with_memory(
                password.expose_secret().as_bytes(),
                salt,
                key,
                blocks.as_mut_slice(),
            )
            .map_err(|_| Error::KeyDerivation)
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const MIB: u32 = 1024;

    fn simulate(target_ms: u64, floor_ms: u64) -> Cost {
        calibrate_with(Duration::from_millis(target_ms), |cost| {
            let work = u64::from(cost.memory_kib / MIN_MEMORY_KIB) * u64::from(cost.passes);
            Ok(Duration::from_millis(floor_ms) * work as u32 / MIN_PASSES)
        })
        .unwrap()
    }

    // Computed with `openssl kdf ... ARGON2ID` (OpenSSL 4.1.0).
    #[test]
    fn argon2id_known_answer_at_floor() {
        let salt = std::array::from_fn(|i| i as u8);
        let key = derive(
            &SecretString::from("not-a-real-password"),
            Cost::FLOOR,
            &salt,
        )
        .unwrap();
        assert_eq!(
            *key.expose_secret(),
            [
                0x85, 0xbc, 0x66, 0x2a, 0x0b, 0x26, 0x3d, 0x23, 0x20, 0x67, 0xf3, 0xa8, 0xfb, 0xe6,
                0xcb, 0x56, 0x6f, 0x63, 0x7c, 0x77, 0x4d, 0x95, 0x8b, 0xd2, 0xc2, 0x0b, 0x42, 0x90,
                0xa6, 0xfc, 0xb9, 0xeb,
            ]
        );
    }

    #[test]
    fn calibration_never_goes_below_the_floor() {
        assert_eq!(simulate(500, 5_000), Cost::FLOOR);
    }

    #[test]
    fn calibration_raises_memory_before_passes() {
        let cost = simulate(500, 100);
        assert_eq!(cost.memory_kib, 256 * MIB);
        assert_eq!(cost.passes, 3);

        let cost = simulate(500, 50);
        assert_eq!(cost.memory_kib, 256 * MIB);
        assert_eq!(cost.passes, 7);
    }

    #[test]
    fn calibration_stays_within_the_accepted_range() {
        assert!(simulate(1_000_000, 1).is_acceptable());
        assert!(
            calibrate_with(Duration::MAX / 4, |_| Ok(Duration::ZERO))
                .unwrap()
                .is_acceptable()
        );
    }

    #[test]
    fn params_round_trip() {
        let params = KdfParams::floor().unwrap();
        assert_eq!(KdfParams::from_bytes(&params.to_bytes()).unwrap(), params);
    }

    #[test]
    fn out_of_range_params_are_rejected() {
        let with = |memory_kib, passes, lanes| {
            let params = KdfParams {
                cost: Cost {
                    memory_kib,
                    passes,
                    lanes,
                },
                salt: [0; SALT_LEN],
            };
            KdfParams::from_bytes(&params.to_bytes())
        };
        assert!(with(64 * MIB, 3, 1).is_ok());
        for result in [
            with(64 * MIB - 1, 3, 1),
            with(64 * MIB, 2, 1),
            with(64 * MIB, 3, 0),
            with(u32::MAX, 3, 1),
            with(64 * MIB, u32::MAX, 1),
            with(64 * MIB, 3, u32::MAX),
        ] {
            assert_eq!(result, Err(Error::InvalidKdfParams));
        }
    }

    #[test]
    fn unknown_version_flag_or_length_is_rejected() {
        let valid = KdfParams::floor().unwrap().to_bytes();
        for at in [0, 1] {
            let mut bytes = valid.clone();
            bytes[at] += 1;
            assert_eq!(KdfParams::from_bytes(&bytes), Err(Error::InvalidKdfParams));
        }
        assert!(KdfParams::from_bytes(&valid[1..]).is_err());
        assert!(KdfParams::from_bytes(&[]).is_err());
    }
}
