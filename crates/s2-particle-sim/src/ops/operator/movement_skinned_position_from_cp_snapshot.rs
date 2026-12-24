// Moves all particles to the entries of a snapshot, carried along by the bones of a model.
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::snapshot::{drawn_entry, Space, Steps};

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_MovementSkinnedPositionFromCPSnapshot",
    list: List::Operators,
    engine: &[0x20B890, 0x20B5C0, 0x124A00, 0xA3F10],
    notes: &[Note::Rounding("the bones at rest are turned back here and stored that way in the game")],
    build,
};

struct ToSkin {
    from: usize,
    point: usize,
    named: bool,
    read: FloatValue,
    random: bool,
    seed: i32,
    start: FloatValue,
    step: FloatValue,
    per_round: FloatValue,
    normal: bool,
    radius: bool,
    mix: FloatValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let point = |v: i32| v.clamp(0, 63) as usize;
    Ok(Built::operator(ToSkin {
        from: point(b.int("m_nSnapshotControlPointNumber")?),
        point: point(b.int("m_nControlPointNumber")?),
        named: b.choice("m_nIndexType")? == 1,
        read: b.float_input("m_flReadIndex")?,
        random: b.bool("m_bRandom")?,
        seed: b.int("m_nRandomSeed")?,
        start: b.float_input("m_nSnapShotStartPoint")?,
        step: b.float_input("m_flIncrement")?,
        per_round: b.float_input("m_nFullLoopIncrement")?,
        normal: b.bool("m_bSetNormal")?,
        radius: b.bool("m_bSetRadius")?,
        mix: b.float_input("m_flInterpolation")?,
    }))
}

impl Operator for ToSkin {
    /// The draws made with a seed of its own.
    type State = i32;

    fn access(&self) -> Access {
        let mut writes = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::HITBOX_RELATIVE.set();
        writes |= Attribute::BONES.set() | Attribute::BONE_WEIGHTS.set();
        if self.normal {
            writes |= Attribute::NORMAL.set();
        }
        if self.radius {
            writes |= Attribute::RADIUS.set();
        }
        Access { writes, ..Access::default() }
    }

    // The strength is not asked for.
    fn run(&self, draws: &mut i32, cx: &mut StepCx, _strength: f32) {
        let mix = self.mix.reader(cx);
        let read = self.named.then(|| self.read.reader(cx));
        let step = truncate(self.step.collection(cx));
        let per_round = truncate(self.per_round.collection(cx));
        let mut next = truncate(self.start.collection(cx)) as u32;
        let Some(snapshot) = cx.snapshot(self.from).cloned() else { return };
        let vector = |a: Attribute, entry| snapshot.vector(a.index() as u8, entry);
        let radius = |entry| snapshot.float(Attribute::RADIUS.index() as u8, entry);
        let whole = snapshot.bones(0).is_some()
            && vector(Attribute::BONE_WEIGHTS, 0).is_some()
            && (!self.normal || vector(Attribute::NORMAL, 0).is_some())
            && (!self.radius || radius(0).is_some());
        let Some(skin) = cx.skin(self.point, snapshot.strings()).filter(|_| whole) else { return };
        let steps = Steps { count: snapshot.count(), step, per_round };
        for i in 0..cx.particles.len() {
            let t = mix.at(cx, i);
            let entry = match &read {
                Some(read) => steps.named(read.at(cx, i)),
                None if self.random => drawn_entry(&mut cx.random, self.seed, draws, steps.count),
                None => steps.take(&mut next),
            };
            let place = vector(Attribute::POSITION, entry).unwrap_or_default();
            let mut space = None;
            if !skin.is_empty() {
                let bones = skin.bones(snapshot.bones(entry).unwrap_or([u16::MAX; 4]));
                let weights = vector(Attribute::BONE_WEIGHTS, entry).unwrap_or_default();
                cx.particles.set(Attribute::BONES, i, Cell::Bones(bones));
                cx.particles.set_vector(Attribute::HITBOX_RELATIVE, i, place);
                cx.particles.set_vector(Attribute::BONE_WEIGHTS, i, weights);
                space = Some(skin.now(bones, weights).map_or(Space::WORLD, |m| Space::of_matrix(&m)));
            }
            let mut toward = |a: Attribute, to: Vec3| {
                let from = cx.particles.vector(a, i);
                cx.particles.set_vector(a, i, std::array::from_fn(|k| (to[k] - from[k]) * t + from[k]));
            };
            let to = space.map_or(place, |s| s.place(place));
            toward(Attribute::POSITION, to);
            toward(Attribute::PREVIOUS_POSITION, to);
            if self.normal {
                let stored = vector(Attribute::NORMAL, entry).unwrap_or_default();
                toward(Attribute::NORMAL, space.map_or(stored, |s| s.normal(stored, cx.reciprocal)));
            }
            if self.radius {
                let stored = radius(entry).unwrap_or_default();
                let (from, to) = (cx.particles.float(Attribute::RADIUS, i), space.map_or(stored, |s| s.largest() * stored));
                cx.particles.set_float(Attribute::RADIUS, i, (to - from) * t + from);
            }
        }
    }
}
