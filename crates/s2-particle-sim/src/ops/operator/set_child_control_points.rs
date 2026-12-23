// Puts control points of the children where particles of this system are.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_SetChildControlPoints", list: List::Operators, engine: &[0x1DF970], notes: &[], build };

const POINTS: i32 = 64;

/// Which way a point is turned.
const VELOCITY: i64 = 1;
const NORMAL: i64 = 2;
const ROTATION: i64 = 4;

struct SetChildren {
    group: i64,
    first: i32,
    number: i32,
    source: FloatValue,
    reverse: bool,
    orient: bool,
    way: i64,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let small = |v: i64| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    let group = b.int("m_nChildGroupID")?.into();
    let first = small(b.int("m_nFirstControlPoint")?.into());
    let number = small(b.int("m_nNumControlPoints")?.into());
    let source = b.float_input("m_nFirstSourcePoint")?;
    let reverse = b.bool("m_bReverse")?;
    let orient = b.bool("m_bSetOrientation")?;
    let way = b.choice("m_nOrientation")?;
    Ok(Built::operator(SetChildren { group, first, number, source, reverse, orient, way }))
}

impl SetChildren {
    /// Forward, left and up for the particle at `place`, which sits at `position`.
    fn axes(&self, cx: &StepCx, place: Option<usize>, position: Vec3) -> Option<[Vec3; 3]> {
        let vector = |a| place.map_or([0.0; 3], |i| cx.particles.vector(a, i));
        let number = |a| place.map_or(0.0, |i| cx.particles.float(a, i));
        let forward = match self.way {
            VELOCITY => math::unit(math::sub(position, vector(Attribute::PREVIOUS_POSITION))),
            NORMAL => math::unit(vector(Attribute::NORMAL)),
            ROTATION => {
                let angles = [Attribute::PITCH, Attribute::YAW, Attribute::ROTATION].map(|a| number(a) * 57.295_776);
                return Some(math::to_axes(math::from_angles(angles)));
            }
            _ => return None,
        };
        (forward != [0.0; 3]).then(|| {
            let (left, up) = math::basis(forward);
            [forward, left, up]
        })
    }
}

impl Operator for SetChildren {
    type State = ();

    fn access(&self) -> Access {
        // The engine lists what its way of turning reads, whether it turns or not.
        let turned = match self.way {
            VELOCITY => Attribute::PREVIOUS_POSITION.set(),
            NORMAL => Attribute::NORMAL.set(),
            ROTATION => Attribute::PITCH.set() | Attribute::YAW.set() | Attribute::ROTATION.set(),
            _ => Attribute::POSITION.set(),
        };
        Access { reads: Attribute::POSITION.set() | turned, ..Access::default() }
    }

    // The strength is not asked.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let count = i32::try_from(cx.particles.len()).unwrap_or(i32::MAX);
        // One value for the system, not that of its first particle (`1DFA94`).
        let source = math::truncate(self.source.collection(cx));
        let first = self.first.clamp(0, POINTS - 1);
        // The number is held to the points after the first as it is written, then after the first as it is used.
        let number = count.wrapping_sub(source).min(self.number.min(POINTS.saturating_sub(self.first))).min(POINTS - first);
        let children: Vec<usize> = cx.children().enumerate().filter(|(_, c)| i64::from(c.group()) == self.group).map(|(k, _)| k).collect();
        for k in children {
            for j in 0..number.max(0) {
                let mut from = source.wrapping_add(j);
                if self.reverse {
                    from = count.wrapping_sub(from).saturating_sub(1).max(0);
                }
                // Blocks of four are found by dividing towards 0; before the first the engine reads
                // memory that is not the particles', here it is 0.
                let place = usize::try_from(from / 4 * 4 + (from & 3)).ok().filter(|&i| i < cx.particles.len());
                let position = place.map_or([0.0; 3], |i| cx.particles.vector(Attribute::POSITION, i));
                let point = (first + j) as usize;
                if !cx.place_child_point(k, point, position) {
                    continue;
                }
                if !self.orient {
                    continue;
                }
                if let Some([forward, left, up]) = self.axes(cx, place, position) {
                    cx.set_child_point(k, point, ControlPoint { position, forward, left, up });
                }
            }
        }
    }
}
