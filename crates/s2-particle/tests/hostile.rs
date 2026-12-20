mod common;

use common::*;
use s2_kv3::Version;
use s2_particle::{Format, ParticleFile};

#[test]
fn never_panics_on_truncated_or_damaged_files() {
    for (version, format) in [(Version::V4, Format::Vpcf(61)), (Version::V5, Format::CURRENT)] {
        let f = file(sample(), version, format);
        let check = |bytes: &[u8]| {
            if let Ok(p) = ParticleFile::read(bytes) {
                let out = p.write().expect("a file that reads writes");
                let again = ParticleFile::read(&out).expect("written output reads");
                assert_eq!(again.write().unwrap(), out);
                let sys = p.system();
                let _ = (sys.all_functions(), sys.children(), sys.references(), sys.behavior_version());
                typed(&p);
                let mut up = p.clone();
                if up.upgrade().is_ok() {
                    typed(&up);
                    let _ = up.write().expect("an upgraded file writes");
                }
            }
        };
        for n in 0..f.len() {
            check(&f[..n]);
        }
        for at in 0..f.len() {
            for v in [0x00, 0x01, 0x7F, 0x80, 0xFF] {
                let mut g = f.clone();
                g[at] = v;
                check(&g);
            }
        }
    }
}

#[cfg(feature = "schema")]
fn typed(p: &ParticleFile) {
    let sys = p.system();
    let objects = sys.typed().into_iter().chain(sys.all_functions().into_iter().filter_map(|f| f.typed().ok()));
    for o in objects {
        for (_, f) in s2_particle::schema::schema().fields(o.class().name) {
            let _ = (o.get(f.name), o.effective(f.name), o.object(f.name), o.objects(f.name));
        }
    }
}

#[cfg(not(feature = "schema"))]
fn typed(_: &ParticleFile) {}
