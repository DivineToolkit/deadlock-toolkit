// Puts new particles at the entries of a snapshot, carried along by the bones of a model.
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::snapshot::{drawn_entry, Snapshot, Space, Steps};

pub static CLASS: ClassDef = ClassDef {
    name: "C_INIT_InitSkinnedPositionFromCPSnapshot",
    list: List::Initializers,
    engine: &[0x15FAA0, 0x15ECB0, 0x15EB20, 0x15E930, 0xA3F10, 0x123B00],
    notes: &[Note::Rounding("the bones at rest are turned back here and stored that way in the game")],
    build,
};

struct Skinned {
    from: usize,
    point: usize,
    named: bool,
    read: FloatValue,
    random: bool,
    seed: i32,
    start: u32,
    step: i32,
    per_round: i32,
    rigid: bool,
    normal: bool,
    color: bool,
    alpha: bool,
    radius: bool,
    /// Least and greatest speed along the normal.
    speed: [f32; 2],
    bone_velocity: f32,
    bone_velocity_most: f32,
    ignore_dt: bool,
}

#[derive(Debug, Clone, Default)]
struct Cursor {
    next: u32,
    draws: i32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let point = |v: i32| v.clamp(0, 63) as usize;
    Ok(Built::initializer(Skinned {
        from: point(b.int("m_nSnapshotControlPointNumber")?),
        point: point(b.int("m_nControlPointNumber")?),
        named: b.choice("m_nIndexType")? == 1,
        read: b.float_input("m_flReadIndex")?,
        random: b.bool("m_bRandom")?,
        seed: b.int("m_nRandomSeed")?,
        start: b.int("m_nSnapShotStartPoint")? as u32,
        step: truncate(b.float("m_flIncrement")?),
        per_round: b.int("m_nFullLoopIncrement")?,
        rigid: b.bool("m_bRigid")?,
        normal: b.bool("m_bSetNormal")?,
        color: b.bool("m_bCopyColor")?,
        alpha: b.bool("m_bCopyAlpha")?,
        radius: b.bool("m_bSetRadius")?,
        speed: [b.float("m_flMinNormalVelocity")?, b.float("m_flMaxNormalVelocity")?],
        bone_velocity: b.float("m_flBoneVelocity")?,
        bone_velocity_most: b.float("m_flBoneVelocityMax")?,
        ignore_dt: b.bool("m_bIgnoreDt")?,
    }))
}

impl Skinned {
    /// Whether the snapshot has all that is asked for: of one that lacks a part nothing is taken.
    fn is_whole(&self, s: &Snapshot) -> bool {
        let vector = |a: Attribute| s.vector(a.index() as u8, 0).is_some();
        let float = |a: Attribute| s.float(a.index() as u8, 0).is_some();
        s.bones(0).is_some()
            && vector(Attribute::BONE_WEIGHTS)
            && (!self.normal || vector(Attribute::NORMAL))
            && (!self.color || vector(Attribute::TINT))
            && (!self.alpha || float(Attribute::ALPHA))
            && (!self.radius || float(Attribute::RADIUS))
    }

    /// How far a particle's bones went, as the velocity they give it.
    fn carried(&self, [now, before]: &[math::Matrix; 2], since: f32) -> Vec3 {
        if before.iter().flatten().any(|v| !v.is_finite()) {
            return [0.0; 3];
        }
        let per = 1.0 / since;
        let [x, y, z]: Vec3 = std::array::from_fn(|k| (per * (now[k][3] - before[k][3])) * self.bone_velocity);
        let most = self.bone_velocity_most;
        if most > 0.0 && (y * y + x * x) + z * z > most * most {
            math::scale(math::unit([x, y, z]), most)
        } else {
            [x, y, z]
        }
    }
}

impl Initializer for Skinned {
    type State = Cursor;

    fn access(&self) -> Access {
        let mut writes = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::HITBOX_RELATIVE.set();
        writes |= Attribute::BONES.set() | Attribute::BONE_WEIGHTS.set();
        for (on, a) in [(self.normal, Attribute::NORMAL), (self.color, Attribute::TINT), (self.alpha, Attribute::ALPHA), (self.radius, Attribute::RADIUS)] {
            if on {
                writes |= a.set();
            }
        }
        Access { writes, ..Access::default() }
    }

    fn create(&self, _: &mut Random) -> Cursor {
        Cursor { next: self.start, draws: 0 }
    }

    // The draws with a seed of its own go on.
    fn restart(&self, cursor: &mut Cursor, _: &mut StepCx) {
        cursor.next = self.start;
    }

    fn run(&self, cursor: &mut Cursor, cx: &mut StepCx, new: Range<usize>) {
        let read = self.named.then(|| self.read.reader(cx));
        let Some(snapshot) = cx.snapshot(self.from).cloned() else { return };
        if snapshot.count() == 0 || !self.is_whole(&snapshot) {
            return;
        }
        let Some(skin) = cx.skin(self.point, snapshot.strings()) else { return };
        let steps = Steps { count: snapshot.count(), step: self.step, per_round: self.per_round };
        let vector = |a: Attribute, entry| snapshot.vector(a.index() as u8, entry).unwrap_or_default();
        let float = |a: Attribute, entry| snapshot.float(a.index() as u8, entry).unwrap_or_default();
        let dt = if self.ignore_dt { 1.0 } else { cx.time.previous_dt };
        let since = skin.since.filter(|_| self.bone_velocity != 0.0);
        for i in new {
            let entry = match &read {
                Some(read) => steps.named(read.at(cx, i)),
                None if self.random => drawn_entry(&mut cx.random, self.seed, &mut cursor.draws, steps.count),
                None => steps.take(&mut cursor.next),
            };
            if self.color {
                cx.particles.set_vector(Attribute::TINT, i, vector(Attribute::TINT, entry));
            }
            if self.alpha {
                cx.particles.set_float(Attribute::ALPHA, i, float(Attribute::ALPHA, entry));
            }
            let place = vector(Attribute::POSITION, entry);
            let mut space = Space::WORLD;
            let mut both = None;
            let (mut along, mut raw) = ([0.0; 3], true);
            if !skin.is_empty() {
                let (bones, weights) = (skin.bones(snapshot.bones(entry).unwrap_or([u16::MAX; 4])), vector(Attribute::BONE_WEIGHTS, entry));
                cx.particles.set(Attribute::BONES, i, Cell::Bones(bones));
                cx.particles.set_vector(Attribute::HITBOX_RELATIVE, i, place);
                cx.particles.set_vector(Attribute::BONE_WEIGHTS, i, weights);
                both = if since.is_some() { skin.both(bones, weights) } else { None };
                space =
                    both.map(|[now, _]| now).or_else(|| skin.now(bones, weights).filter(|_| since.is_none())).map_or(Space::WORLD, |m| Space::of_matrix(&m));
                raw = self.rigid;
            }
            if self.normal {
                let stored = vector(Attribute::NORMAL, entry);
                let normal = if raw { stored } else { space.normal(stored, cx.reciprocal) };
                cx.particles.set_vector(Attribute::NORMAL, i, normal);
                if !skin.is_empty() {
                    let speed = (self.speed[1] - self.speed[0]) * cx.random.query() + self.speed[0];
                    along = math::scale(math::scale(normal, speed), dt);
                }
            }
            if self.radius {
                let stored = float(Attribute::RADIUS, entry);
                cx.particles.set_float(Attribute::RADIUS, i, if raw { stored } else { space.largest() * stored });
            }
            let (position, mut previous) = match (skin.is_empty(), self.rigid) {
                (true, _) => (place, place),
                // The operator that carries it along puts it in its place.
                (_, true) => ([0.0; 3], [0.0; 3]),
                _ => (space.place(place), space.place(math::add(along, place))),
            };
            if let (Some(both), Some(since)) = (&both, since) {
                previous = math::sub(previous, math::scale(self.carried(both, since), dt));
            }
            cx.particles.set_vector(Attribute::POSITION, i, position);
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, previous);
        }
    }
}
