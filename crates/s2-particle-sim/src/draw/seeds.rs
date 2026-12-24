use crate::math::Vec3;

/// The numbers the engine's vertex programs make a texture's random values with, for each of its uses: `fract(random * k)` with
/// the [`random`](super::SpriteRecord::random) of the particle.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct FactorSeeds {
    pub scale: f32,
    pub offset: [f32; 2],
    pub rotation: f32,
    pub zoom: f32,
    pub distortion: f32,
    pub blend: f32,
    /// For [`randomize_offsets`](super::SpriteTexture::randomize_offsets).
    pub randomize: [f32; 2],
}

const fn seeds([scale, u, v]: Vec3, [rotation, zoom, distortion]: Vec3, [blend, x, y]: Vec3) -> FactorSeeds {
    FactorSeeds { scale, offset: [u, v], rotation, zoom, distortion, blend, randomize: [x, y] }
}

/// For the base texture and the four layers over it: where the engine uses its program for textures without sheets, then where it
/// uses the one with, which can have such textures too.
pub const FACTOR_SEEDS: [[FactorSeeds; 2]; 5] = [
    [
        seeds([5657.411, 1231.6704, 1542.8706], [2969.8618, 1944.3452, 2704.2253], [4574.431, 1718.4362, 1271.8901]),
        seeds([33.658, 7.327_656, 9.179_099], [17.668_79, 11.567_618, 16.088_423], [27.214_956, 10.223_603, 7.566_937]),
    ],
    [
        seeds([169.494_66, 36.900_547, 46.224_03], [88.976_34, 58.252_11, 81.017_94], [137.048_84, 51.483_93, 38.105_52]),
        seeds([63.179_84, 13.754_832, 17.230_198], [33.1663, 21.713_717, 30.199_772], [51.085_526, 19.190_85, 14.203_99]),
    ],
    [
        seeds([59.664_104, 12.989_424, 16.271_399], [31.320_713, 20.505_424, 28.519_262], [48.242_794, 18.122_946, 13.413_588]),
        seeds([78.207_89, 17.026_577, 21.3286], [41.055_286, 26.878_574, 37.383_137], [63.236_805, 23.755_613, 17.582_573]),
    ],
    [
        seeds([19.181_442, 4.175_976, 5.2311], [10.069_311, 6.592_299, 9.168_672], [15.5096, 5.826_355, 4.312_341]),
        seeds([146.178_79, 31.824_467, 39.8654], [76.736_66, 50.238_888, 69.873_02], [118.196_25, 44.401_745, 32.863_68]),
    ],
    [
        seeds([3.053_348, 0.664_742, 0.832_699], [1.602_857, 1.049_378, 1.459_491], [2.468_855, 0.927_453, 0.686_449]),
        seeds([333.924_26, 72.698_38, 91.066_73], [175.293_76, 114.763_46, 159.614_79], [270.0022, 101.429_35, 75.072_31]),
    ],
];

/// For the rotation of each of the five where it has a sheet, and so is a factor on the animation's rate.
pub const SHEET_RATE_SEEDS: [f32; 5] = [1.347, 3.5802, 5.734, 832.234, 48.376];

/// For [`AlphaReference`](super::AlphaReference): the reference and the window.
pub const REFERENCE_SEEDS: [f32; 2] = [238.84, 84.7456];
