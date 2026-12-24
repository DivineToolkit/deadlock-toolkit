// Gives new particles a place in the hitboxes or on the bones of the model at a control point, without moving them there.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_INIT_SetHitboxToModel",
    list: List::Initializers,
    engine: &[0x12FED0, 0x123B00, 0x4F560, 0x4EB80],
    notes: &[Note::Rounding("where a hitbox is comes from a matrix in the game and is given as a rotation here")],
    build,
};

struct SetHitbox {
    hitboxes: HitboxInput,
    point: usize,
    tries: i32,
    even: bool,
    wanted: i32,
    /// Keeps to the hitbox that the first particle of each hundred already has.
    keeps: bool,
    scale: VectorValue,
    bias: Vec3,
    shell: FloatValue,
}

/// More tries than any file asks for; each particle takes as long as it has tries.
const MOST_TRIES: i32 = 1024;

/// So many particles share one hitbox to keep to.
const CHUNK: usize = 100;

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let tries = b.int("m_nForceInModel")?;
    if !(0..=MOST_TRIES).contains(&tries) {
        return Err(BuildError(Reason::Field { field: format!("m_nForceInModel = {tries}") }));
    }
    let point = b.int("m_nControlPointNumber")?.clamp(0, 63) as usize;
    let set = SetHitbox {
        hitboxes: b.hitboxes(Some(point))?,
        point,
        tries,
        even: b.bool("m_bEvenDistribution")?,
        wanted: b.int("m_nDesiredHitbox")?,
        keeps: b.bool("m_bMaintainHitbox")?,
        scale: b.vector_input("m_vecHitBoxScale")?,
        bias: b.vector("m_vecDirectionBias")?,
        shell: b.float_input("m_flShellSize")?,
    };
    Ok(Built::initializer(set))
}

impl Initializer for SetHitbox {
    type State = ();

    fn access(&self) -> Access {
        let writes = Attribute::HITBOX.set() | Attribute::HITBOX_RELATIVE.set();
        Access { reads: Attribute::CREATION_TIME.set(), writes, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let Some(hitboxes) = cx.hitboxes(&self.hitboxes, false) else { return };
        let scale = self.scale.collection(cx);
        let shell = self.shell.collection(cx);
        let from = cx.points.get(self.point).position;
        let mut number = cx.batch_number();
        for first in new.clone().step_by(CHUNK) {
            let hitbox = if self.keeps { cx.particles.int(Attribute::HITBOX, first) } else { self.wanted };
            let pick = Pick { tries: self.tries, hitbox, scale, shell, bias: self.bias, even: self.even, by_volume: false, from };
            for i in first..new.end.min(first + CHUNK) {
                let picked = cx.pick(&pick, &hitboxes, &mut number);
                if cx.is_pending(Attribute::HITBOX_RELATIVE) {
                    cx.particles.set_vector(Attribute::HITBOX_RELATIVE, i, picked.relative);
                }
                if cx.is_pending(Attribute::HITBOX) {
                    cx.particles.set(Attribute::HITBOX, i, Cell::Int(picked.hitbox));
                }
            }
        }
    }
}
