//! What a page passes for an effect on a hero, from the model's and a clip's files: at rest, and while the clip plays.
//! cargo test -p s2-particle-sim --release --test hero_model -- --ignored --nocapture

mod common;

use std::error::Error;
use std::sync::Arc;

use common::*;
use s2_anim::{Clip, Skeleton};
use s2_model::Model;
use s2_particle_sim::model::{Bone, Hitbox, HitboxSet, HitboxShape};
use s2_particle_sim::{Attribute, ControlPoint, ModelShape, Pose, Sim, Transform};
use s2_testkit::Corpus;
use s2_vpk::VpkArchive;

/// What the simulation has to know of a model, once for each.
fn shape(model: &Model<'_>) -> s2_model::Result<ModelShape> {
    let place = |p: s2_model::BonePose| Transform { position: p.position, rotation: p.rotation, scale: p.scale };
    let bones = model.skeleton()?.into_iter().zip(model.bind_pose()?).map(|(b, p)| Bone { name: b.name, bind: place(p) });
    let hitbox = |b: s2_model::Hitbox| Hitbox {
        shape: match b.shape {
            s2_model::HitboxShape::Sphere => HitboxShape::Sphere { center: b.min, radius: b.radius },
            s2_model::HitboxShape::Capsule => HitboxShape::Capsule { ends: [b.min, b.max], radius: b.radius },
            _ => HitboxShape::Box { mins: b.min, maxs: b.max },
        },
        bone: b.bone,
    };
    let set = |s: s2_model::HitboxSet| HitboxSet { name: s.name, boxes: s.hitboxes.into_iter().map(hitbox).collect() };
    Ok(ModelShape { bones: bones.collect(), hitbox_sets: model.hitbox_sets()?.into_iter().map(set).collect() })
}

/// The bones of a model that stands at `place`, `seconds` into a clip that goes round and round. A bone the clip does not move
/// stays as it is at rest. An additive clip has to be put on another pose first.
fn posed(bones: &[s2_model::Bone], skeleton: &Skeleton, clip: &Clip, place: Transform, seconds: f32) -> s2_anim::Result<Pose> {
    let tracks = clip.sample(if clip.duration() > 0.0 { seconds / clip.duration() } else { 0.0 })?;
    let mut all: Vec<Transform> = Vec::with_capacity(bones.len());
    for (bone, track) in bones.iter().zip(skeleton.track_order(bones.iter().map(|b| b.name.as_str()))) {
        let local = match track.and_then(|t| tracks.get(t)) {
            Some(t) => Transform { position: t.translation, rotation: t.rotation, scale: t.scale },
            None => Transform { position: bone.position, rotation: bone.rotation, scale: bone.scale },
        };
        // A parent comes before its bones.
        let parent = usize::try_from(bone.parent).ok().and_then(|p| all.get(p)).copied().unwrap_or(place);
        all.push(parent.then(local));
    }
    Ok(Pose { place, bones: all, bounds: None })
}

/// A burst in the hitboxes of the model at control point 0, held to its bones.
fn on_the_hero() -> Sim {
    let inits = vec![init(Attribute::LIFETIME, num(9.0)), class("C_INIT_CreateOnModel", vec![])];
    let file = effect(vec![
        ("m_Emitters", arr(vec![burst(200.0)])),
        ("m_Initializers", arr(inits)),
        ("m_Operators", arr(vec![class("C_OP_LockToBone", vec![])])),
        ("m_nMaxParticles", int(200)),
    ]);
    sim(&file, 1)
}

/// The place of each particle in its hitbox, 0 to 1 along each side.
fn places(sim: &Sim, shape: &ModelShape, pose: &Pose) -> Vec<[f32; 3]> {
    let boxes = &shape.hitbox_sets[0].boxes;
    let place = |i: usize| {
        let b = &boxes[sim.particles().int(Attribute::HITBOX, i) as usize];
        let bone = shape.bones.iter().position(|bone| bone.name.eq_ignore_ascii_case(&b.bone)).map_or(pose.place, |k| pose.bones[k]);
        let [low, high] = match b.shape {
            HitboxShape::Box { mins, maxs } => [mins, maxs],
            HitboxShape::Sphere { center: c, radius: r } => [c.map(|v| v - r), c.map(|v| v + r)],
            HitboxShape::Capsule { ends: [a, b], radius: r } => [std::array::from_fn(|k| a[k].min(b[k]) - r), std::array::from_fn(|k| a[k].max(b[k]) + r)],
        };
        let p = bone.relative(sim.particles().vector(Attribute::POSITION, i));
        std::array::from_fn(|k| (p[k] - low[k]) / (high[k] - low[k]))
    };
    (0..sim.count()).map(place).collect()
}

const HERO: &str = "models/heroes_staging/haze/haze.vmdl_c";

#[test]
#[ignore = "reads the installed game"]
fn particles_stay_on_a_hero_at_rest_and_in_a_clip() -> Result<(), Box<dyn Error>> {
    let Some(corpus) = Corpus::open() else { return Ok(()) };
    let game = VpkArchive::open(corpus.install().game_vpk())?;
    let read = |path: &str| game.get(path).ok_or_else(|| format!("{path} is not in the game")).map(|e| game.read(e));
    let bytes = read(HERO)??;
    let model = Model::parse(&bytes)?;
    let (bones, shape) = (model.skeleton()?, Arc::new(shape(&model)?));

    // At rest: the control point and the model at the same place.
    let place = Transform { position: [100.0, 50.0, 0.0], ..Transform::IDENTITY };
    let mut sim = on_the_hero();
    sim.set_point(0, ControlPoint::at(place.position));
    sim.set_model(0, Some(Arc::clone(&shape)));
    let rest = Arc::new(Pose::rest(&shape, place));
    sim.set_pose(0, Arc::clone(&rest));
    sim.step(FRAME);
    let start = places(&sim, &shape, &rest);
    assert!(start.len() == 200 && start.iter().flatten().all(|v| (-0.01..=1.01).contains(v)));

    // The longest of its clips that is a whole pose.
    let mut clips: Vec<(String, Clip)> = Vec::new();
    for e in game.entries().into_iter().filter(|e| e.extension() == "vnmclip_c" && e.path().contains("/haze/")) {
        clips.extend(Clip::parse(&game.read(e)?).ok().filter(|c| !c.is_additive()).map(|c| (e.path().to_owned(), c)));
    }
    let (path, clip) = clips.iter().max_by(|a, b| a.1.duration().total_cmp(&b.1.duration())).ok_or("no clip")?;
    let skeleton = Skeleton::parse(&read(&format!("{}_c", clip.skeleton()))??)?;
    let moved = skeleton.track_order(bones.iter().map(|b| b.name.as_str())).iter().flatten().count();
    println!("{path}: {} s, {moved} of {} bones, {} hitboxes", clip.duration(), bones.len(), shape.hitbox_sets[0].boxes.len());

    // While it plays: the pose of each frame before its step, from the first on.
    let mut sim = on_the_hero();
    sim.set_model(0, Some(Arc::clone(&shape)));
    let mut first = Vec::new();
    for k in 0..120 {
        let pose = Arc::new(posed(&bones, &skeleton, clip, place, k as f32 * FRAME)?);
        sim.set_point(0, ControlPoint::at(place.position));
        sim.set_pose(0, Arc::clone(&pose));
        sim.step(FRAME);
        let now = places(&sim, &shape, &pose);
        if first.is_empty() {
            first = now;
        } else {
            let off = first.iter().zip(&now).flat_map(|(a, b)| (0..3).map(move |k| (a[k] - b[k]).abs())).fold(0.0, f32::max);
            assert!(off < 0.02, "frame {k}: {off}");
        }
    }
    assert_eq!(sim.remarks(), []);
    Ok(())
}
