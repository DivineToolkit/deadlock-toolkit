//! The engine's table of random numbers, read from the user's own `particles.dll`.

use std::fmt;

/// Numbers in the random table.
pub const RANDOM_LEN: usize = 4096;

/// Where the table starts in the `particles.dll` of build 27545739, as a file offset.
pub const RANDOM_FILE_OFFSET: usize = 0x547520;

// FNV-1a over the table's 16,384 bytes in build 27545739.
const RANDOM_HASH: u64 = 0x4DC3_12E6_FD5B_1CC8;

/// Where the random numbers come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The table the classes were checked with.
    Verified,
    /// A table of the engine's shape with other numbers: a game update changed it.
    NewBuild,
    /// This crate's own numbers: the same distribution, never the game's values.
    Substitute,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TableError {
    #[error("the random table has {0} numbers instead of {RANDOM_LEN}")]
    Length(usize),
    #[error("the numbers are not every k/4096 exactly once, as in the engine's random table")]
    Shape,
}

/// The tables a simulation reads.
#[derive(Clone)]
pub struct Tables {
    random: Vec<f32>,
    source: Source,
}

impl fmt::Debug for Tables {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tables").field("source", &self.source).finish_non_exhaustive()
    }
}

impl Tables {
    /// The table as numbers.
    pub fn from_random(values: &[f32]) -> Result<Tables, TableError> {
        if values.len() != RANDOM_LEN {
            return Err(TableError::Length(values.len()));
        }
        let mut seen = vec![false; RANDOM_LEN];
        for v in values {
            match rank(*v).and_then(|k| seen.get_mut(k)) {
                Some(s) if !*s => *s = true,
                _ => return Err(TableError::Shape),
            }
        }
        let source = if hash(values) == RANDOM_HASH { Source::Verified } else { Source::NewBuild };
        Ok(Tables { random: values.to_vec(), source })
    }

    /// The table as little-endian bytes.
    pub fn from_random_bytes(bytes: &[u8]) -> Result<Tables, TableError> {
        if bytes.len() != RANDOM_LEN * 4 {
            return Err(TableError::Length(bytes.len() / 4));
        }
        Tables::from_random(&floats(bytes).collect::<Vec<_>>())
    }

    /// Finds the table in the bytes of a `particles.dll` by its shape, whatever the build; without one, the substitute.
    pub fn from_particles_dll(image: &[u8]) -> Tables {
        find_random(image).and_then(|at| image.get(at..at + RANDOM_LEN * 4)).and_then(|b| Tables::from_random_bytes(b).ok()).unwrap_or_else(Tables::substitute)
    }

    /// A table of the same shape with this crate's own numbers.
    pub fn substitute() -> Tables {
        let mut random: Vec<f32> = (0..RANDOM_LEN).map(|k| k as f32 / RANDOM_LEN as f32).collect();
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        for i in (1..RANDOM_LEN).rev() {
            state = state.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
            random.swap(i, ((state >> 33) % (i as u64 + 1)) as usize);
        }
        Tables { random, source: Source::Substitute }
    }

    pub fn random_source(&self) -> Source {
        self.source
    }

    /// Entry `index & 0xFFF`.
    pub fn random(&self, index: i32) -> f32 {
        self.random.get((index & 0xFFF) as usize).copied().unwrap_or(0.0)
    }
}

/// The offset of the first run of 4096 floats that holds every `k/4096` exactly once.
pub fn find_random(image: &[u8]) -> Option<usize> {
    // Entry 0 marks a value not seen yet; positions count from 1.
    let mut last = vec![0_usize; RANDOM_LEN];
    let mut start = 0;
    for (i, v) in floats(image).enumerate() {
        let Some(seen) = rank(v).and_then(|k| last.get_mut(k)) else {
            start = i + 1;
            continue;
        };
        start = start.max(*seen);
        *seen = i + 1;
        if i + 1 - start == RANDOM_LEN {
            return Some(start * 4);
        }
    }
    None
}

fn floats(bytes: &[u8]) -> impl Iterator<Item = f32> + '_ {
    bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b))
}

// The table rounds k/4096 to about six decimals; its largest error is 0.0021/4096.
fn rank(v: f32) -> Option<usize> {
    let scaled = v * RANDOM_LEN as f32;
    let k = scaled.round();
    ((0.0..RANDOM_LEN as f32).contains(&k) && (scaled - k).abs() < 0.01 && !v.is_sign_negative()).then_some(k as usize)
}

fn hash(values: &[f32]) -> u64 {
    values.iter().flat_map(|v| v.to_le_bytes()).fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(values: &[f32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    #[test]
    fn substitute_has_the_shape_and_is_stable() {
        let t = Tables::substitute();
        assert_eq!(Tables::from_random(&t.random).unwrap().random_source(), Source::NewBuild);
        assert_eq!(t.random_source(), Source::Substitute);
        assert_eq!(t.random, Tables::substitute().random);
        assert_ne!(t.random[..4], [0.0, 1.0 / 4096.0, 2.0 / 4096.0, 3.0 / 4096.0]);
    }

    #[test]
    fn index_wraps_both_ways() {
        let t = Tables::substitute();
        assert_eq!(t.random(4096 + 7), t.random[7]);
        assert_eq!(t.random(-1), t.random[4095]);
        assert_eq!(t.random(i32::MIN), t.random[0]);
    }

    #[test]
    fn found_by_shape_after_look_alikes() {
        let t = Tables::substitute();
        let mut image = vec![0_u8; 64];
        // A run that breaks near its end, then one with a repeated value.
        image.extend(bytes(&t.random[..4000]));
        image.extend(bytes(&[7.5]));
        image.extend(bytes(&[t.random[9]]));
        let at = image.len();
        image.extend(bytes(&t.random));
        image.extend([1, 2, 3]);
        assert_eq!(find_random(&image), Some(at));
        assert_eq!(Tables::from_particles_dll(&image).random, t.random);
    }

    #[test]
    fn refuses_other_shapes() {
        let t = Tables::substitute();
        assert_eq!(Tables::from_random(&t.random[1..]).unwrap_err(), TableError::Length(4095));
        assert_eq!(Tables::from_random_bytes(&[0; 5]).unwrap_err(), TableError::Length(1));
        for bad in [f32::NAN, 1.0, -0.25, t.random[0], 0.00012] {
            let mut v = t.random.clone();
            v[5] = bad;
            assert_eq!(Tables::from_random(&v).unwrap_err(), TableError::Shape, "{bad}");
        }
        assert_eq!(Tables::from_particles_dll(b"MZ").random_source(), Source::Substitute);
    }
}
