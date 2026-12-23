// Carries particles along with the hitbox or bone they belong to, less as they age.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_LockToBone",
    list: List::Operators,
    engine: &[0x1ED170, 0x1ECD80, 0x1ECDD0, 0x1ECF70, 0x4EB80],
    notes: &[Note::Rounding("where a hitbox is comes from a matrix in the game and is given as a rotation here")],
    build,
};

struct LockToBone {
    hitboxes: HitboxInput,
    transform: TransformValue,
    fade_start: f32,
    fade_end: f32,
    jump_squared: f32,
    previous_scale: f32,
    rigid: bool,
    field: Attribute,
    previous_field: Attribute,
    turns: Turns,
    rigid_rotation: bool,
    rotation: VectorValue,
    rotation_lerp: FloatValue,
}

/// What follows the turn of the hitbox.
#[derive(Clone, Copy, PartialEq)]
enum Turns {
    Nothing,
    Angles,
    Normal,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let point = b.model_input("m_modelInput")?;
    let hitboxes = b.hitboxes(point)?;
    let jump = b.float("m_flJumpThreshold")?;
    let field = b.attribute("m_nFieldOutput")?;
    let previous_field = b.attribute("m_nFieldOutputPrev")?;
    for (name, a) in [("m_nFieldOutput", field), ("m_nFieldOutputPrev", previous_field)] {
        if a.kind() != AttributeKind::Vector && a != Attribute::UNUSED {
            return Err(BuildError(Reason::Field { field: format!("{name} = {a}") }));
        }
    }
    let turns = match b.choice("m_nRotationSetType")? {
        0 => Turns::Nothing,
        2 => Turns::Normal,
        _ => Turns::Angles,
    };
    let lock = LockToBone {
        hitboxes,
        transform: b.transform("m_transformInput")?,
        fade_start: b.float("m_flLifeTimeFadeStart")?,
        fade_end: b.float("m_flLifeTimeFadeEnd")?,
        jump_squared: jump * jump,
        previous_scale: b.float("m_flPrevPosScale")?,
        rigid: b.bool("m_bRigid")?,
        field,
        previous_field,
        turns,
        rigid_rotation: b.bool("m_bRigidRotationLock")?,
        rotation: b.vector_input("m_vecRotation")?,
        rotation_lerp: b.float_input("m_flRotLerp")?,
    };
    Ok(Built::operator(lock))
}

/// The turn from one rotation to another.
fn turn(now: [f32; 4], before: [f32; 4]) -> [f32; 4] {
    let [x, y, z, w] = before;
    let square = (z * z + w * w) + (x * x + y * y);
    let back = if square == 0.0 { math::IDENTITY } else { [-x / square, -y / square, -z / square, w / square] };
    math::product(now, back)
}

fn toward(from: Vec3, to: Vec3, part: f32) -> Vec3 {
    std::array::from_fn(|k| (to[k] - from[k]) * part + from[k])
}

impl LockToBone {
    /// How much of a hitbox's turn a rotation takes on, whatever it was before.
    fn rotate(&self, cx: &mut StepCx, i: usize, turn: [f32; 4], part: f32) {
        if self.turns == Turns::Normal {
            let normal = cx.particles.vector(Attribute::NORMAL, i);
            let to = math::rotate(turn, if self.rigid_rotation { [1.0, 0.0, 0.0] } else { normal });
            cx.particles.set_vector(Attribute::NORMAL, i, toward(normal, to, part));
            return;
        }
        let angles = math::angles_of_rows(&math::to_rows(turn));
        for (field, angle) in [Attribute::PITCH, Attribute::YAW, Attribute::ROTATION].into_iter().zip(angles) {
            let now = cx.particles.float(field, i);
            cx.particles.set_float(field, i, (angle.to_radians() - now) * part + now);
        }
    }
}

impl Operator for LockToBone {
    type State = ();

    fn access(&self) -> Access {
        let turned = match self.turns {
            Turns::Nothing => AttributeSet::EMPTY,
            Turns::Angles => Attribute::ROTATION.set() | Attribute::YAW.set() | Attribute::PITCH.set(),
            Turns::Normal => Attribute::NORMAL.set(),
        };
        let own = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::CREATION_TIME.set();
        Access {
            reads: own | Attribute::HITBOX.set() | Attribute::HITBOX_RELATIVE.set() | turned,
            writes: self.field.set() | self.previous_field.set() | turned,
            ..Access::default()
        }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let Some(hitboxes) = cx.hitboxes(&self.hitboxes, false).filter(Hitboxes::have_moved) else { return };
        let time = cx.time;
        let from = self.transform.at(&cx.points, &time, time.current - time.dt).position;
        let [x, y, z] = math::sub(self.transform.at(&cx.points, &time, time.current).position, from);
        let jumped = (y * y + x * x) + z * z > self.jump_squared;
        let (start, end) = (self.fade_start, if self.fade_end <= 0.0 { 1.0e20 } else { self.fade_end });
        let per_fade = if self.fade_end > start { 1.0 / (self.fade_end - start) } else { 0.0 };
        let previous_scale = if jumped { 1.0 } else { self.previous_scale };
        let previous = (previous_scale != 0.0 && self.previous_field != Attribute::UNUSED).then_some(self.previous_field);
        let mut rotation = self.rotation.reader(cx);
        let rotation_lerp = self.rotation_lerp.reader(cx);

        let valid = |k: i32| usize::try_from(k).ok().filter(|k| *k < hitboxes.now.len());
        // Hitboxes are listed as particles name them; what belongs to none goes by the last one listed.
        let mut turns = vec![None; hitboxes.now.len()];
        let mut last = None;
        for i in 0..cx.particles.len() {
            let Some(k) = valid(cx.particles.int(Attribute::HITBOX, i)) else { continue };
            let (Some(slot @ None), Some(now), Some(before)) = (turns.get_mut(k), hitboxes.now.get(k), hitboxes.before.get(k)) else { continue };
            let q = now.transform.rotation;
            *slot = Some(if self.rigid_rotation { q } else { turn(q, before.transform.rotation) });
            last = Some(k);
        }
        let Some(last) = last else { return };

        let per_step = 1.0 / time.dt;
        for first in (0..cx.particles.lanes()).step_by(4) {
            let group: [usize; 4] = std::array::from_fn(|k| first + k);
            let ages = group.map(|i| cx.age(i));
            let named = group.map(|i| valid(cx.particles.int(Attribute::HITBOX, i)));
            let active: [Option<usize>; 4] = std::array::from_fn(|k| named[k].filter(|_| ages[k] < end || jumped));
            // The engine stays at a group of four where nothing moves, so none after it moves either (`1EDB24`).
            if active == [None; 4] {
                break;
            }
            for (k, i) in group.into_iter().enumerate() {
                let hitbox = active[k].unwrap_or(last);
                let (Some(now), Some(before)) = (hitboxes.now.get(hitbox), hitboxes.before.get(hitbox)) else { continue };
                let age = ages[k];
                let lived = age.min(time.dt) * per_step;
                let fade = if self.rigid { 1.0 } else { (1.0 - (age - start) * per_fade) * strength };
                if active[k].is_some() {
                    let relative = cx.particles.vector(Attribute::HITBOX_RELATIVE, i);
                    let place = now.at(relative);
                    if self.rigid {
                        cx.particles.set_vector(self.field, i, place);
                        if let Some(field) = previous {
                            cx.particles.set_vector(field, i, place);
                        }
                    } else {
                        let mut moved = math::scale(math::sub(place, before.at(relative)), lived);
                        if !jumped && start < age {
                            moved = math::scale(moved, fade);
                        }
                        cx.particles.set_vector(self.field, i, math::add(cx.particles.vector(self.field, i), moved));
                        if let Some(field) = previous {
                            cx.particles.set_vector(field, i, math::add(math::scale(moved, previous_scale), cx.particles.vector(field, i)));
                        }
                    }
                }
                if self.turns == Turns::Nothing {
                    continue;
                }
                // Also what moved with nothing turns.
                let mut turn = turns.get(hitbox).copied().flatten().unwrap_or(math::IDENTITY);
                let mut part = fade * lived;
                if self.rigid_rotation {
                    let [roll, pitch, yaw] = rotation.at(cx, i);
                    turn = math::product(turn, math::from_angles([pitch, yaw, roll]));
                    part = rotation_lerp.at(cx, i);
                }
                self.rotate(cx, i, turn, part);
            }
        }
    }
}
