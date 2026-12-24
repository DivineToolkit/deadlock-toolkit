// Gives each new particle one attribute of an entry of a snapshot.
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::snapshot::{drawn_entry, stored, Space};

pub static CLASS: ClassDef =
    ClassDef { name: "C_INIT_InitFromCPSnapshot", list: List::Initializers, engine: &[0x15D350, 0x15C910, 0x123B00], notes: &[], build };

struct FromSnapshot {
    point: Option<usize>,
    read: Attribute,
    write: Attribute,
    local: Option<usize>,
    /// Whether vectors are taken out of the local space.
    turns: bool,
    /// Which of pitch, yaw and roll the attribute is, when it is taken out of the local space.
    angle: Option<usize>,
    increment: FloatValue,
    manual: FloatValue,
    random: bool,
    seed: i32,
    reverse: bool,
}

/// The next entry, and the draws made with a seed of its own.
#[derive(Debug, Clone, Default)]
struct Cursor {
    entry: usize,
    draws: i32,
}

const BOX_ANGLES: usize = 43;

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    // No file names the parts of its snapshot, and of an unknown part the engine takes nothing.
    let named = !b.text("m_strSnapshotSubset")?.is_empty();
    let point = b.int("m_nControlPointNumber")?;
    let write = b.attribute("m_nAttributeToWrite")?;
    let read = if b.int("m_nAttributeToRead")? == -1 { write } else { b.attribute("m_nAttributeToRead")? };
    let local = usize::try_from(b.int("m_nLocalSpaceCP")?).ok();
    let angles = b.bool("m_bLocalSpaceAngles")?;
    let turns =
        local.is_some() && (matches!(write, Attribute::POSITION | Attribute::PREVIOUS_POSITION | Attribute::NORMAL) || angles && write.index() == BOX_ANGLES);
    let angle = match write {
        _ if !angles => None,
        Attribute::ROTATION => Some(2),
        Attribute::YAW => Some(1),
        Attribute::PITCH => Some(0),
        _ => None,
    };
    // The engine would read a matrix nobody set.
    b.expect("m_nLocalSpaceCP", angle.is_none() || local.is_some());
    // It starts anew only for a greater version (`15D350`), and all snapshots from files are of the same one.
    b.ignore(&["m_bResetSnapshotIndexOnChanges"]);
    Ok(Built::initializer(FromSnapshot {
        point: usize::try_from(point).ok().filter(|_| !named),
        read,
        write,
        local,
        turns,
        angle,
        increment: b.float_input("m_nSnapShotIncrement")?,
        manual: b.float_input("m_nManualSnapshotIndex")?,
        random: b.bool("m_bRandom")?,
        seed: b.int("m_nRandomSeed")?,
        reverse: b.bool("m_bReverse")?,
    }))
}

impl FromSnapshot {
    fn space(&self, cx: &StepCx) -> Space {
        let space = self.local.map_or(Space::WORLD, |p| Space::of(&cx.points.get(p)));
        if self.write == Attribute::POSITION {
            space
        } else {
            space.at_origin()
        }
    }

    fn put(&self, cx: &mut StepCx, i: usize, cell: Cell, space: &Space) {
        let cell = match cell {
            Cell::Vector(v) if self.write == Attribute::PREVIOUS_POSITION => {
                let dt = if cx.time.previous_dt == 0.0 { 0.033333335 } else { cx.time.previous_dt };
                let way = math::scale(v, dt);
                Cell::Vector(math::sub(cx.particles.vector(Attribute::POSITION, i), if self.turns { space.place(way) } else { way }))
            }
            Cell::Vector(v) if self.turns => Cell::Vector(space.place(v)),
            Cell::Float(v) => Cell::Float(self.angle.map_or(v, |which| space.angle(which, v))),
            cell => cell,
        };
        cx.particles.set(self.write, i, cell);
        if self.write == Attribute::POSITION {
            cx.particles.set(Attribute::PREVIOUS_POSITION, i, cell);
        }
    }
}

impl Initializer for FromSnapshot {
    type State = Cursor;

    fn access(&self) -> Access {
        let position = self.write == Attribute::POSITION;
        let previous = self.write == Attribute::PREVIOUS_POSITION;
        Access {
            reads: if previous { Attribute::POSITION.set() } else { AttributeSet::EMPTY },
            writes: if position { self.write.set() | Attribute::PREVIOUS_POSITION.set() } else { self.write.set() },
            ..Access::default()
        }
    }

    fn run(&self, cursor: &mut Cursor, cx: &mut StepCx, new: Range<usize>) {
        let step = usize::try_from(truncate(self.increment.collection(cx))).unwrap_or(0).max(1);
        let manual = self.manual.reader(cx);
        let Some(snapshot) = self.point.and_then(|p| cx.snapshot(p)).cloned() else { return };
        let count = snapshot.count();
        if count == 0 || stored(&snapshot, self.read, self.write, 0).is_none() {
            return;
        }
        // The engine's loop over vectors adds the increment on both of its sides.
        let step = if self.write.kind() == AttributeKind::Vector { 2 * step - 1 } else { step };
        let space = self.space(cx);
        cursor.entry = cursor.entry.min(count - 1);
        for i in new {
            let entry = if self.manual.literal() != Some(-1.0) {
                usize::try_from(truncate(manual.at(cx, i))).unwrap_or(0) % count
            } else if self.random {
                drawn_entry(&mut cx.random, self.seed, &mut cursor.draws, count)
            } else {
                let entry = if self.reverse { count - cursor.entry - 1 } else { cursor.entry };
                cursor.entry = (cursor.entry + step) % count;
                entry
            };
            if let Some(cell) = stored(&snapshot, self.read, self.write, entry) {
                self.put(cx, i, cell, &space);
            }
        }
    }
}
