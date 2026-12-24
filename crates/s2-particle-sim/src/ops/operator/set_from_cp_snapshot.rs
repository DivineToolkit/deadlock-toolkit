// Moves one attribute of all particles to the entries of a snapshot.
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::snapshot::{drawn_entry, stored, Space};

pub static CLASS: ClassDef = ClassDef { name: "C_OP_SetFromCPSnapshot", list: List::Operators, engine: &[0x2047F0], notes: &[], build };

struct ToSnapshot {
    point: Option<usize>,
    read: Attribute,
    write: Attribute,
    local: Option<usize>,
    random: bool,
    seed: i32,
    reverse: bool,
    start: FloatValue,
    increment: FloatValue,
    mix: FloatValue,
    between: bool,
    /// Whether the position before goes along with the position.
    previous: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    // No file names the parts of its snapshot, and of an unknown part the engine takes nothing.
    let named = !b.text("m_strSnapshotSubset")?.is_empty();
    let point = b.int("m_nControlPointNumber")?;
    let write = b.attribute("m_nAttributeToWrite")?;
    let read = if b.int("m_nAttributeToRead")? == -1 { write } else { b.attribute("m_nAttributeToRead")? };
    let turned = matches!(write, Attribute::POSITION | Attribute::PREVIOUS_POSITION | Attribute::NORMAL);
    Ok(Built::operator(ToSnapshot {
        point: usize::try_from(point).ok().filter(|_| !named),
        read,
        write,
        local: usize::try_from(b.int("m_nLocalSpaceCP")?).ok().filter(|_| turned),
        random: b.bool("m_bRandom")?,
        seed: b.int("m_nRandomSeed")?,
        reverse: b.bool("m_bReverse")?,
        start: b.float_input("m_nSnapShotStartPoint")?,
        increment: b.float_input("m_nSnapShotIncrement")?,
        mix: b.float_input("m_flInterpolation")?,
        between: b.bool("m_bSubSample")?,
        previous: b.bool("m_bPrev")? && write == Attribute::POSITION,
    }))
}

/// Goes through the entries as the engine does.
struct Walk {
    count: usize,
    first: usize,
    step: usize,
    next: usize,
    /// The entry below the start, for what lies between two.
    below: usize,
    /// How far the walk is since it last began at the start.
    since: usize,
}

impl ToSnapshot {
    /// The next particle's entry, and the one its value lies between.
    fn entry(&self, walk: &mut Walk, cx: &mut StepCx, draws: &mut i32) -> (usize, usize) {
        let one_by_one = self.random || self.reverse || walk.step != 1;
        let below = if self.reverse { (walk.count - 1).saturating_sub(walk.below) } else { walk.below + walk.since };
        if !one_by_one {
            let entry = walk.next;
            (walk.next, walk.since) = (walk.next + 1, walk.since + 1);
            if walk.next == walk.count {
                (walk.next, walk.since) = (walk.first, 0);
            }
            return (entry, below);
        }
        if self.random {
            return (drawn_entry(&mut cx.random, self.seed, draws, walk.count), below);
        }
        // Of vectors the engine can go one entry past the last and read what is there; here it is the first.
        let at = walk.next % walk.count;
        walk.next = (at + walk.step) % walk.count;
        (if self.reverse { walk.count - at - 1 } else { at }, below)
    }

    /// A stored vector as the attribute has it for a particle.
    fn value(&self, v: Vec3, cx: &StepCx, i: usize, space: Option<&Space>) -> Vec3 {
        let placed = |v| space.map_or(v, |s| s.place(v));
        if self.write != Attribute::PREVIOUS_POSITION {
            return placed(v);
        }
        let dt = if cx.time.dt == 0.0 { 0.033333335 } else { cx.time.dt };
        math::sub(cx.particles.vector(Attribute::POSITION, i), placed(math::scale(v, dt)))
    }
}

fn mixed(from: Vec3, to: Vec3, t: f32) -> Vec3 {
    std::array::from_fn(|k| (to[k] - from[k]) * t + from[k])
}

impl Operator for ToSnapshot {
    /// The draws made with a seed of its own.
    type State = i32;

    fn access(&self) -> Access {
        let writes = if self.previous { self.write.set() | Attribute::PREVIOUS_POSITION.set() } else { self.write.set() };
        let reads = if self.write == Attribute::PREVIOUS_POSITION { Attribute::POSITION.set() } else { AttributeSet::EMPTY };
        Access { reads, writes, ..Access::default() }
    }

    // The strength is not asked for.
    fn run(&self, draws: &mut i32, cx: &mut StepCx, _strength: f32) {
        let mix = self.mix.reader(cx);
        let Some(snapshot) = self.point.and_then(|p| cx.snapshot(p)).cloned() else { return };
        let count = snapshot.count();
        if count == 0 || stored(&snapshot, self.read, self.write, 0).is_none() {
            return;
        }
        let space = self.local.map(|p| Space::of(&cx.points.get(p)));
        let space = space.map(|s| if self.write == Attribute::POSITION { s } else { s.at_origin() }).filter(|s| *s != Space::WORLD);
        let start = self.start.collection(cx).min((count - 1) as f32).max(0.0);
        let step = usize::try_from(truncate(self.increment.collection(cx))).unwrap_or(0).max(1);
        let (first, below) = (start.ceil() as usize, start.floor() as usize);
        let share = start - start.floor();
        let mut walk = Walk { count, first, step, next: first, below, since: 0 };
        let plain = self.mix.literal() == Some(1.0) && !self.between && space.is_none() && first == 0 && self.write != Attribute::PREVIOUS_POSITION;
        let plain = plain && !self.random && !self.reverse && step == 1;
        for i in 0..cx.particles.len() {
            let t = mix.at(cx, i);
            let (entry, other) = self.entry(&mut walk, cx, draws);
            let Some(cell) = stored(&snapshot, self.read, self.write, entry) else { return };
            let Cell::Vector(v) = cell else {
                cx.particles.set(self.write, i, cell);
                continue;
            };
            let mut to = self.value(v, cx, i, space.as_ref());
            if let (true, Some(Cell::Vector(w))) = (self.between, stored(&snapshot, self.read, self.write, other)) {
                to = mixed(self.value(w, cx, i, space.as_ref()), to, share);
            }
            let put = |cx: &mut StepCx, a: Attribute| {
                let new = if plain { to } else { mixed(cx.particles.vector(a, i), to, t) };
                cx.particles.set_vector(a, i, new);
            };
            put(cx, self.write);
            if self.previous {
                put(cx, Attribute::PREVIOUS_POSITION);
            }
        }
    }
}
