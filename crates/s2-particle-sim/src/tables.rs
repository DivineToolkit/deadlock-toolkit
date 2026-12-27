//! The engine's tables of random numbers and of noise, read from the user's own `particles.dll`.

use std::fmt;

/// Numbers in the random table.
pub const RANDOM_LEN: usize = 4096;

/// Where the table starts in the `particles.dll` of build 27678042, as a file offset.
pub const RANDOM_FILE_OFFSET: usize = 0x547920;

// FNV-1a over the table's 16,384 bytes, the same in builds 27545739 and 27678042.
const RANDOM_HASH: u64 = 0x4DC3_12E6_FD5B_1CC8;

/// Bytes of the noise tables: 256 vectors, then three orders of 0 to 255 as 32-bit integers.
pub const NOISE_BYTES: usize = NOISE_LEN * (3 + 3) * 4;

const NOISE_LEN: usize = 256;

// FNV-1a over the noise tables' bytes, the same in both.
const NOISE_HASH: u64 = 0x86EF_FACD_10FF_DEBE;

/// Where a table comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Source {
    /// The table the classes were checked with.
    Verified,
    /// A table of the engine's shape with other numbers: a game update changed it.
    NewBuild,
    /// This crate's own numbers: the same distribution, never the game's values. The caller asked for them.
    Substitute,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TableError {
    #[error("the random table has {0} numbers instead of {RANDOM_LEN}")]
    Length(usize),
    #[error("the numbers are not every k/4096 exactly once, as in the engine's random table")]
    Shape,
    #[error("no random table in this file; is it the game's particles.dll?")]
    RandomNotFound,
    #[error("no noise tables in this file")]
    NoiseNotFound,
    #[error("the noise tables have {0} bytes instead of {NOISE_BYTES}")]
    NoiseLength(usize),
    #[error("the bytes are not 256 vectors and three orders of 0 to 255, as in the engine's noise tables")]
    NoiseShape,
}

/// The tables a simulation reads.
#[derive(Clone)]
pub struct Tables {
    random: Vec<f32>,
    source: Source,
    noise: Noise,
}

#[derive(Clone)]
struct Noise {
    vectors: Vec<[f32; 3]>,
    /// For x and for y, then which vector.
    orders: [Vec<u32>; 3],
    source: Source,
}

impl fmt::Debug for Tables {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tables").field("random", &self.source).field("noise", &self.noise.source).finish_non_exhaustive()
    }
}

impl Tables {
    /// The random table as numbers; the noise tables stay the substitute.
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
        let source = if hash(&values.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()) == RANDOM_HASH { Source::Verified } else { Source::NewBuild };
        Ok(Tables { random: values.to_vec(), source, ..Tables::substitute() })
    }

    /// The random table as little-endian bytes.
    pub fn from_random_bytes(bytes: &[u8]) -> Result<Tables, TableError> {
        if bytes.len() != RANDOM_LEN * 4 {
            return Err(TableError::Length(bytes.len() / 4));
        }
        Tables::from_random(&floats(bytes).collect::<Vec<_>>())
    }

    /// The same with these noise tables, [`NOISE_BYTES`] little-endian bytes.
    pub fn with_noise_bytes(self, bytes: &[u8]) -> Result<Tables, TableError> {
        Ok(Tables { noise: Noise::read(bytes)?, ..self })
    }

    /// Finds the tables in the bytes of a `particles.dll` by their shape, whatever the build. A file without them is an
    /// error; [`Tables::substitute`] is the caller's choice then.
    pub fn from_particles_dll(image: &[u8]) -> Result<Tables, TableError> {
        let part = |at: Option<usize>, len: usize| at.and_then(|at| image.get(at..at + len));
        let random = part(find_random(image), RANDOM_LEN * 4).ok_or(TableError::RandomNotFound)?;
        let noise = part(find_noise(image), NOISE_BYTES).ok_or(TableError::NoiseNotFound)?;
        Tables::from_random_bytes(random)?.with_noise_bytes(noise)
    }

    /// Tables of the same shape with this crate's own numbers. No simulation with them is exact.
    pub fn substitute() -> Tables {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut random: Vec<f32> = (0..RANDOM_LEN).map(|k| k as f32 / RANDOM_LEN as f32).collect();
        shuffle(&mut random, &mut state);
        let orders = [(); 3].map(|()| {
            let mut order: Vec<u32> = (0..NOISE_LEN as u32).collect();
            shuffle(&mut order, &mut state);
            order
        });
        let vectors = random.as_chunks::<3>().0.iter().map(|v| v.map(|c| c * 2.0 - 1.0)).filter(is_direction).take(NOISE_LEN).collect();
        Tables { random, source: Source::Substitute, noise: Noise { vectors, orders, source: Source::Substitute } }
    }

    pub fn random_source(&self) -> Source {
        self.source
    }

    pub fn noise_source(&self) -> Source {
        self.noise.source
    }

    /// Whether both tables hold the game's numbers.
    pub fn are_the_games(&self) -> bool {
        self.source != Source::Substitute && self.noise.source != Source::Substitute
    }

    /// The noise vector of a lattice point (`370B80`).
    pub(crate) fn noise(&self, [x, y, z]: [u32; 3]) -> [f32; 3] {
        let [first, second, last] = &self.noise.orders;
        let of = |order: &[u32], i: u32| order.get((i & 0xFF) as usize).copied().unwrap_or(0);
        let i = of(last, of(second, of(first, x).wrapping_add(y)).wrapping_add(z));
        self.noise.vectors.get(i as usize).copied().unwrap_or_default()
    }

    /// Entry `index & 0xFFF`.
    pub fn random(&self, index: i32) -> f32 {
        self.random.get((index & 0xFFF) as usize).copied().unwrap_or(0.0)
    }
}

impl Noise {
    fn read(bytes: &[u8]) -> Result<Noise, TableError> {
        let (vectors, orders) = bytes.split_at_checked(NOISE_LEN * 12).ok_or(TableError::NoiseLength(bytes.len()))?;
        if bytes.len() != NOISE_BYTES {
            return Err(TableError::NoiseLength(bytes.len()));
        }
        let vectors: Vec<[f32; 3]> = floats(vectors).collect::<Vec<_>>().as_chunks::<3>().0.to_vec();
        let orders: Vec<u32> = integers(orders).collect();
        let (parts, _) = orders.as_chunks::<NOISE_LEN>();
        let [Some(a), Some(b), Some(c)] =
            [0, 1, 2].map(|i| parts.get(i).filter(|p| each_once(p.iter().map(|v| Some(*v as usize)), NOISE_LEN).next().is_some()))
        else {
            return Err(TableError::NoiseShape);
        };
        if !vectors.iter().all(is_direction) {
            return Err(TableError::NoiseShape);
        }
        let source = if hash(bytes) == NOISE_HASH { Source::Verified } else { Source::NewBuild };
        Ok(Noise { vectors, orders: [a, b, c].map(|p| p.to_vec()), source })
    }
}

// The engine's vectors are 1 to 1.39 long.
fn is_direction(v: &[f32; 3]) -> bool {
    v.iter().all(|c| (-1.0..=1.0).contains(c)) && v.iter().map(|c| c * c).sum::<f32>() > 0.25
}

fn shuffle<T>(values: &mut [T], state: &mut u64) {
    for i in (1..values.len()).rev() {
        *state = state.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
        values.swap(i, ((*state >> 33) % (i as u64 + 1)) as usize);
    }
}

/// The offset of the first run of 4096 floats that holds every `k/4096` exactly once.
#[doc(hidden)]
pub fn find_random(image: &[u8]) -> Option<usize> {
    each_once(floats(image).map(rank), RANDOM_LEN).next().map(|i| i * 4)
}

/// The offset of the noise tables.
#[doc(hidden)]
pub fn find_noise(image: &[u8]) -> Option<usize> {
    each_once(integers(image).map(|v| Some(v as usize)), NOISE_LEN)
        .filter_map(|i| (i * 4).checked_sub(NOISE_LEN * 12))
        .find(|at| image.get(*at..at + NOISE_BYTES).is_some_and(|b| Noise::read(b).is_ok()))
}

/// Where every run starts that holds each number below `len` exactly once.
fn each_once(ranks: impl Iterator<Item = Option<usize>>, len: usize) -> impl Iterator<Item = usize> {
    // Entry 0 marks a number not seen yet; positions count from 1.
    let mut last = vec![0_usize; len];
    let mut start = 0;
    ranks.enumerate().filter_map(move |(i, rank)| {
        let Some(seen) = rank.and_then(|k| last.get_mut(k)) else {
            start = i + 1;
            return None;
        };
        start = start.max(*seen);
        *seen = i + 1;
        (i + 1 - start == len).then_some(start)
    })
}

fn integers(bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
    bytes.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b))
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

fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01B3))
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
        assert_eq!(Tables::from_particles_dll(&image).unwrap_err(), TableError::NoiseNotFound);
        image.resize(image.len().next_multiple_of(4), 0);
        image.extend(noise_bytes(&t));
        let read = Tables::from_particles_dll(&image).unwrap();
        assert_eq!((read.random_source(), read.noise_source(), read.are_the_games()), (Source::NewBuild, Source::NewBuild, true));
        assert_eq!((read.random, t.are_the_games()), (t.random, false));
    }

    fn noise_bytes(t: &Tables) -> Vec<u8> {
        let orders = t.noise.orders.iter().flatten().flat_map(|v| v.to_le_bytes());
        bytes(t.noise.vectors.as_flattened()).into_iter().chain(orders).collect()
    }

    #[test]
    fn noise_tables_are_found_by_their_shape() {
        let t = Tables::substitute();
        assert_eq!((t.noise.vectors.len(), t.noise_source()), (256, Source::Substitute));
        let noise = noise_bytes(&t);
        assert_eq!(noise.len(), NOISE_BYTES);
        // Orders without vectors in front come first.
        let mut image = [vec![0; 4000], noise[3072..].to_vec()].concat();
        let at = image.len();
        image.extend(&noise);
        assert_eq!(find_noise(&image), Some(at));
        assert_eq!(Tables::from_particles_dll(&image).unwrap_err(), TableError::RandomNotFound);
        let read = Tables::from_random(&t.random).unwrap();
        assert_eq!([read.random_source(), read.noise_source()], [Source::NewBuild, Source::Substitute]);
        assert!(!read.are_the_games());
        let read = read.with_noise_bytes(&noise).unwrap();
        assert_eq!((read.noise_source(), read.are_the_games()), (Source::NewBuild, true));
        assert_eq!(noise_bytes(&read), noise);
        for i in [[0, 0, 0], [255, 256, 511], [3, 200, 77]] {
            assert_eq!(read.noise(i), t.noise(i));
        }
        let first = t.noise.orders[0][3] as usize;
        let second = t.noise.orders[1][(first + 200) % 256] as usize;
        assert_eq!(t.noise([3, 200, 77]), t.noise.vectors[t.noise.orders[2][(second + 77) % 256] as usize]);
    }

    #[test]
    fn refuses_other_noise() {
        let t = Tables::substitute();
        let noise = noise_bytes(&t);
        let read = |b: &[u8]| t.clone().with_noise_bytes(b).map(|t| t.noise_source());
        assert_eq!(read(&noise), Ok(Source::NewBuild));
        assert_eq!([read(&noise[1..]), read(&[])], [Err(TableError::NoiseLength(NOISE_BYTES - 1)), Err(TableError::NoiseLength(0))]);
        for (at, with) in [(0, 7.5_f32.to_le_bytes()), (8, f32::NAN.to_le_bytes()), (3072, [0xFF, 1, 0, 0]), (NOISE_BYTES - 4, [0xFF; 4])] {
            let mut bad = noise.clone();
            bad[at..at + 4].copy_from_slice(&with);
            assert_eq!(read(&bad), Err(TableError::NoiseShape), "{at}");
        }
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
        assert_eq!([&b"MZ"[..], &[], &[0; 40_000]].map(|b| Tables::from_particles_dll(b).unwrap_err()), [const { TableError::RandomNotFound }; 3]);
    }
}
