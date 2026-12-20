//! Malformed and hostile textures return errors: no panic, no hang, no allocation past the limits.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::{Duration, Instant};

use crate::testutil::{lz4, mip_table, ramp, Tex};
use crate::{Error, Flags, Limits, Texture};

const LIMIT: Duration = Duration::from_secs(5);

// Small textures that cover the layout's paths: extra data, a cube, a volume, an array of volumes, compressed mips, a sheet.
fn samples() -> Vec<Vec<u8>> {
    let mut plain = Tex::new(28, 8, 4, 2);
    plain.extra = vec![(1, vec![7; 16]), (3, vec![0, 0, 6, 0, 3, 0])];
    let mut cube = Tex::new(1, 8, 8, 2);
    cube.flags = Flags::CUBE.0;
    let mut volume = Tex::new(1, 4, 4, 3);
    (volume.flags, volume.depth) = (Flags::VOLUME.0, 4);
    let mut both = Tex::new(4, 4, 4, 2);
    (both.flags, both.depth) = (Flags::ARRAY.0 | Flags::VOLUME.0, 3);
    let mut packed = Tex::new(4, 16, 16, 2);
    let m0 = lz4(&[5; 1024]);
    packed.extra = vec![(4, mip_table(1, &[m0.len() as u32, 256]))];
    let mut sheet = Tex::new(4, 1, 1, 1);
    sheet.extra = vec![(
        2,
        [
            &[1u8, 0, 0, 0, 1, 0, 0, 0][..],
            &[0; 4],
            &[0; 4],
            &8u32.to_le_bytes(),
            &1u32.to_le_bytes(),
            &[0; 16],
            &[0; 4],
            &4u32.to_le_bytes(),
            &1u32.to_le_bytes(),
            &[0; 32],
        ]
        .concat(),
    )];
    vec![
        plain.file(&ramp(160, 0)),
        cube.file(&ramp(240, 1)),
        volume.file(&ramp(72, 2)),
        both.file(&ramp(576, 4)),
        packed.file(&[&ramp(256, 3)[..], &m0].concat()),
        sheet.file(&[0; 4]),
        Tex::new(16, 4, 4, 1).file(b"\x89PNG\r\n\x1a\n"),
    ]
}

/// Everything a reader may call; a rebuilt file reads back with the same DATA block and pixels.
fn exercise(bytes: &[u8], case: &str) {
    let start = Instant::now();
    let small = Limits { max_bytes: 1 << 20 };
    let run = catch_unwind(AssertUnwindSafe(|| {
        let Ok(t) = Texture::parse(bytes) else { return };
        let _ = (t.fill_size(), t.display_size(), t.display_mip_size(200), t.is_ycocg(), t.sheet());
        #[cfg(feature = "decode")]
        let _ = t.decode_with(0, 0, small);
        if let Ok(l) = t.layout() {
            for level in &l.levels {
                let _ = t.mip_with(level.mip, small);
                for layer in [0, level.layers.saturating_sub(1), level.layers] {
                    let _ = t.layer_with(level.mip, layer, small);
                    #[cfg(feature = "decode")]
                    let _ = t.decode_with(level.mip, layer, small);
                }
            }
            let _ = (t.unpacked(), t.unpacked_with(small));
        }
        let out = t.rebuild(t.data().to_vec(), t.pixels().to_vec()).unwrap();
        let back = Texture::parse(&out).unwrap();
        assert_eq!((back.data(), back.pixels()), (t.data(), t.pixels()), "{case}");
    }));
    assert!(run.is_ok(), "panicked: {case}");
    assert!(start.elapsed() < LIMIT, "took {:?}: {case}", start.elapsed());
}

#[test]
fn every_truncation_is_handled() {
    for (s, f) in samples().iter().enumerate() {
        for len in 0..f.len() {
            exercise(&f[..len], &format!("sample {s} cut at {len}"));
        }
    }
}

#[test]
fn every_byte_replaced_is_handled() {
    for (s, f) in samples().iter().enumerate() {
        for at in 0..f.len() {
            for v in [0x00, 0x01, 0x7F, 0x80, 0xFF] {
                let mut g = f.clone();
                g[at] = v;
                exercise(&g, &format!("sample {s} byte {at} = {v:#04x}"));
            }
        }
    }
}

#[test]
fn huge_claims_fail_before_allocating() {
    // 65535 x 65535 BC7 with 16 mips over 64 bytes of pixels.
    let mut t = Tex::new(20, 65535, 65535, 16);
    t.depth = 65535;
    let f = t.file(&[0; 64]);
    assert!(matches!(Texture::parse(&f).unwrap().layout(), Err(Error::Layout { have: 64, .. })));
    // An array of volumes whose layer count times face size passes u64.
    let mut a = Tex::new(4, 65535, 65535, 1);
    (a.flags, a.depth) = (Flags::ARRAY.0 | Flags::VOLUME.0, 65535);
    assert!(matches!(Texture::parse(&a.file(&[0; 64])).unwrap().layout(), Err(Error::Layout { .. })));
    // A one-byte LZ4 mip that claims 1 GiB.
    let mut z = Tex::new(4, 16384, 16384, 1);
    z.extra = vec![(4, mip_table(1, &[1]))];
    let f = z.file(&[0]);
    assert!(matches!(Texture::parse(&f).unwrap().layout(), Err(Error::MipTable(_))));
    // Allowed by the ratio, refused by the limit.
    z.extra = vec![(4, mip_table(2, &[64]))];
    let f = z.file(&[0; 64]);
    let tex = Texture::parse(&f).unwrap();
    assert!(matches!(tex.mip_with(0, Limits { max_bytes: 1 << 20 }), Err(Error::TooLarge { .. })));
    assert!(matches!(tex.mip(0), Err(Error::Decompress { .. })));
}
