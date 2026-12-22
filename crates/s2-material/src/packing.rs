//! How the game's shaders read a normal from a texture: which slots hold one, how it is packed, and the unpacking.
//!
//! The texture compiler writes a slot named `g_t…NormalRoughness…` through its filter `HemiOctIsoRoughness_RG_B`:
//! the upper half of an octahedron laid on the diagonals of red and green, roughness in blue, alpha 1. In
//! `resourcecompiler.dll` the encode is `0x18014A0E0`: with `s = |x| + |y| + z` it writes `(x + y) / s` to red
//! (`0x18014A32E`, moved there by the `_RG_B` step at `0x180143220`) and `(x - y) / s` to green (`0x18014A334`).
//! Every pbr pixel program that binds `g_tNormalRoughness` holds the inverse. The textures are linear.
//!
//! **Which way y points.** Both unpackers give y up the picture, towards its first row. The shaders bend the
//! surface normal `N` by a tangent `T` with handedness sign `w` as `z * N + x * T - y * B`, `B = cross(N, T) * w`:
//! with a minus, because in the game's meshes `B` runs down the picture. A caller that adds `y * cross(N, T) * w`
//! must negate either `w` or y, and only one of them; with neither or both, bumps become dents.

use crate::{Kind, Material, Value};

/// How a normal slot's texture is packed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NormalPacking {
    /// Hemi-octahedral normal in red and green, roughness in blue: [`unpack_normal_roughness`].
    HemiOctRoughness,
    /// x in alpha and y in green, no roughness: [`unpack_normal_alpha_green`].
    AlphaGreen,
}

/// A slot of a material that holds a normal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct NormalSlot<'m> {
    /// The slot's name in the shader, e.g. `g_tNormalRoughness`.
    pub slot: &'m str,
    /// The `.vtex` path the material names, without `_c`.
    pub texture: &'m str,
    pub packing: NormalPacking,
}

// The slots each shader file builds with a normal filter and its shader reads as the base normal, in layer order.
fn table(shader: &str) -> (&'static [&'static str], NormalPacking) {
    let slots: &[&str] = match shader.to_ascii_lowercase().as_str() {
        "pbr.vfx" | "citadel_overlay.vfx" | "zipline.vfx" | "projected_decals.vfx" => &["g_tNormalRoughness"],
        "environment_layer.vfx" | "environment_texture_set.vfx" => &["g_tNormalRoughness1"],
        "environment_blend.vfx" => &["g_tNormalRoughness1", "g_tNormalRoughness2", "g_tNormalRoughness3", "g_tNormalRoughnessOverlay"],
        "environment_parallax_layered.vfx" => &["g_tNormalRoughness", "g_tNormalRoughness2"],
        "citadel_snow.vfx" => &["g_tNormalRoughness", "g_tOverlayNormalRoughness", "g_tSlushNormalRoughness"],
        "generic.vfx" => return (&["g_tNormal"], NormalPacking::AlphaGreen),
        _ => &[],
    };
    (slots, NormalPacking::HemiOctRoughness)
}

/// Every normal slot the material fills, base layer first and overlay last. Empty for a shader without a normal
/// map (`environment_simple.vfx`) and for one whose packing has not been traced (`refract.vfx`, `cables.vfx`,
/// `simple_water.vfx`).
///
/// For `projected_decals.vfx`, `environment_texture_set.vfx` and `citadel_snow.vfx` the packing rests on the
/// compiler's filter alone; for the others the shader's own unpacking was read too.
pub fn normal_slots<'m>(m: &'m Material<'_>) -> Vec<NormalSlot<'m>> {
    let (slots, packing) = table(m.shader());
    let filled = |&slot: &&'static str| match m.get(Kind::Texture, slot) {
        Some(Value::Texture(texture)) => Some(NormalSlot { slot, texture, packing }),
        _ => None,
    };
    slots.iter().filter_map(filled).collect()
}

/// The first of [`normal_slots`]: the normal of the base layer.
pub fn normal_slot<'m>(m: &'m Material<'_>) -> Option<NormalSlot<'m>> {
    normal_slots(m).into_iter().next()
}

/// The unit tangent-space normal and the roughness (1 is rough) of a [`NormalPacking::HemiOctRoughness`] texel.
/// z points away from the surface and is never 0; y points up the picture (see the [module](self) on handedness).
///
/// With R, G and B as bytes: `x = (R + G - 256) / 255`, `y = (R - G) / 255`, `z = 1 - |x| - |y|`, normalised;
/// roughness is `B / 255`. 128, 128 is exactly flat. Rounding can take z down to `-1 / 255`, so the shader lifts it
/// to `max(|x|, |y|) / 128`, and so does this. The environment shaders also scale x and y by the material's
/// `g_fLayerNormalStrength*`, which is not done here.
pub fn unpack_normal_roughness(rgb: [u8; 3]) -> ([f32; 3], f32) {
    let [r, g, b] = rgb.map(f32::from);
    let (x, y) = ((r + g - 256.0) / 255.0, (r - g) / 255.0);
    let [x, y, z] = unit([x, y, 1.0 - x.abs() - y.abs()]);
    (unit([x, y, z.abs().max(x.abs().max(y.abs()) / 128.0)]), b / 255.0)
}

/// The unit tangent-space normal of a [`NormalPacking::AlphaGreen`] texel; y as in [`unpack_normal_roughness`].
///
/// `x = 2 A - 1`, `y = 2 G - 1`, `z = sqrt(max(0, 1 - x² - y²))`. The shader then scales x and y by the material's
/// `g_flBumpStrength`, which is not done here.
pub fn unpack_normal_alpha_green(rgba: [u8; 4]) -> [f32; 3] {
    let [_, g, _, a] = rgba.map(|v| f32::from(v) / 255.0 * 2.0 - 1.0);
    unit([a, g, (1.0 - a * a - g * g).max(0.0).sqrt()])
}

// The callers' vectors are never zero.
fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    v.map(|x| x / l)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{doc, set_member, with_data, Mat};
    use s2_kv3::Value as Kv;
    use std::f32::consts::FRAC_1_SQRT_2;

    fn material(shader: &str, textures: &[(&'static str, &'static str)]) -> Vec<u8> {
        let mat = Mat { textures: textures.to_vec(), ..Mat::sample() };
        let mut v = mat.data_value();
        set_member(&mut v, "m_shaderName", Kv::String(shader.into()));
        with_data(&doc(v, mat.version))
    }

    fn slots(shader: &str, textures: &[(&'static str, &'static str)]) -> Vec<(String, String, NormalPacking)> {
        let bytes = material(shader, textures);
        let m = Material::parse(&bytes).unwrap();
        let all = normal_slots(&m);
        assert_eq!(normal_slot(&m), all.first().copied());
        all.iter().map(|s| (s.slot.to_owned(), s.texture.to_owned(), s.packing)).collect()
    }

    fn near(got: [f32; 3], want: [f32; 3]) {
        assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() < 6e-5), "{got:?}, want {want:?}");
    }

    // Worked by hand from the shader's arithmetic.
    #[test]
    fn unpacks_the_shader_s_vectors() {
        for (r, g, n) in [
            (128, 128, [0.0, 0.0, 1.0]),
            (255, 255, [1.0, 0.0, 0.0078]),
            (0, 0, [-1.0, 0.0, 0.0078]),
            (255, 128, [FRAC_1_SQRT_2, FRAC_1_SQRT_2, 0.0056]),
            (192, 64, [0.0, 0.7099, 0.7043]),
        ] {
            near(unpack_normal_roughness([r, g, 0]).0, n);
        }
        assert_eq!(unpack_normal_roughness([128, 128, 0]).0, [0.0, 0.0, 1.0]);
        assert_eq!([0, 51, 255].map(|b| unpack_normal_roughness([9, 200, b]).1), [0.0, 0.2, 1.0]);
    }

    #[test]
    fn every_pair_of_bytes_gives_a_unit_normal_above_the_surface() {
        for r in 0..=255u8 {
            for g in 0..=255u8 {
                for n in [unpack_normal_roughness([r, g, 0]).0, unpack_normal_alpha_green([0, g, 0, r])] {
                    let l = n.iter().map(|v| v * v).sum::<f32>();
                    assert!((l - 1.0).abs() < 1e-5 && n[2] >= 0.0, "{r} {g}: {n:?}");
                }
                assert!(unpack_normal_roughness([r, g, 0]).0[2] > 0.0, "{r} {g}");
            }
        }
    }

    #[test]
    fn unpacks_alpha_and_green() {
        // Red and blue are not read.
        near(unpack_normal_alpha_green([7, 255, 9, 128]), [0.0039, 1.0, 0.0]);
        near(unpack_normal_alpha_green([0, 128, 0, 204]), [0.6, 0.00392, 0.79999]);
        near(unpack_normal_alpha_green([255, 0, 255, 128]), [0.0039, -1.0, 0.0]);
    }

    #[test]
    fn each_shader_names_its_normal_slots() {
        use NormalPacking::{AlphaGreen, HemiOctRoughness};
        let all: Vec<(&str, &str)> = vec![
            ("g_tColor", "c.vtex"),
            ("g_tNormal", "n.vtex"),
            ("g_tNormalRoughness", "nr.vtex"),
            ("g_tNormalRoughness1", "nr1.vtex"),
            ("g_tNormalRoughness2", "nr2.vtex"),
            ("g_tNormalRoughness3", "nr3.vtex"),
            ("g_tNormalRoughnessOverlay", "nro.vtex"),
        ];
        let nr = ("g_tNormalRoughness".to_owned(), "nr.vtex".to_owned(), HemiOctRoughness);
        let of = |s: &str, t: &str| (s.to_owned(), t.to_owned(), HemiOctRoughness);
        for shader in ["pbr.vfx", "PBR.vfx", "citadel_overlay.vfx", "zipline.vfx", "projected_decals.vfx"] {
            assert_eq!(slots(shader, &all), std::slice::from_ref(&nr), "{shader}");
        }
        for shader in ["environment_layer.vfx", "environment_texture_set.vfx"] {
            assert_eq!(slots(shader, &all), [of("g_tNormalRoughness1", "nr1.vtex")], "{shader}");
        }
        assert_eq!(
            slots("environment_blend.vfx", &all),
            [
                of("g_tNormalRoughness1", "nr1.vtex"),
                of("g_tNormalRoughness2", "nr2.vtex"),
                of("g_tNormalRoughness3", "nr3.vtex"),
                of("g_tNormalRoughnessOverlay", "nro.vtex")
            ]
        );
        assert_eq!(slots("environment_parallax_layered.vfx", &all), [nr, of("g_tNormalRoughness2", "nr2.vtex")]);
        assert_eq!(slots("generic.vfx", &all), [("g_tNormal".to_owned(), "n.vtex".to_owned(), AlphaGreen)]);
        for shader in ["environment_simple.vfx", "refract.vfx", "nothing.vfx", ""] {
            assert_eq!(slots(shader, &all), [], "{shader}");
        }
        // Only slots the material fills.
        assert_eq!(slots("pbr.vfx", &[("g_tNormalRoughness1", "x.vtex")]), []);
        assert_eq!(slots("environment_blend.vfx", &[("g_tNormalRoughness2", "x.vtex")]), [of("g_tNormalRoughness2", "x.vtex")]);
    }
}
