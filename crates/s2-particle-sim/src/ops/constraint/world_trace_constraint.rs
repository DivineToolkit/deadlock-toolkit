// Stops particles where they meet the world: they stay, bounce, slide, stick or die.
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::world::{Again, Look, Plane, Planes, TraceSet};

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_WorldTraceConstraint",
    list: List::Constraints,
    engine: &[0xEEE70, 0xFEC30, 0xFC7D0, 0xEE4E0, 0xEE860, 0xEE8A0, 0xEE940],
    notes: &[Note::Rounding("the game makes directions unit length with the processor's approximate root")],
    build,
};

struct WorldTrace {
    kind: Kind,
    ray: Ray,
    world_only: bool,
    /// From this speed on a line has to confirm that a plane is where the particle goes.
    confirm: f32,
    /// How many of a group of four can ask.
    most: f32,
    radius: FloatValue,
    bounce: FloatValue,
    slide: FloatValue,
    random: FloatValue,
    decay: bool,
    kill: bool,
    kill_bounce: bool,
    /// Those slower than this die, when it is not below 0.
    min_speed: f32,
    normal: bool,
    /// Where a particle stuck, all zero while it did not.
    stick: Option<Attribute>,
    stop: FloatValue,
}

enum Kind {
    Off,
    Particle,
    Planes { kind: usize, look: Look, point: usize, offset: Vec3, again: Again, ray: Ray },
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let (world_only, brush_only) = (b.bool("m_bWorldOnly")?, b.bool("m_bBrushOnly")?);
    let water = if b.bool("m_bIncludeWater")? { WATER } else { 0 };
    let ignore = b.int("m_nIgnoreCP")?;
    let ray = b.ray(if brush_only { 0x3001 } else { 0xC_3001 } | water, ignore)?;
    let fixed = world_only || brush_only || matches!(ray.set, TraceSet::Static | TraceSet::StaticAndKeyframed);
    // The least one only counts at a lower particle detail than the game's highest; the engine never reads the other.
    b.ignore(&["m_nCollisionModeMin", "m_flTraceTolerance"]);
    let point = usize::try_from(b.int("m_nCP")?).unwrap_or(0);
    let offset = b.vector("m_vecCpOffset")?;
    let again = Again { every: b.float("m_flRetestRate")?, moved: b.float("m_flCpMovementTolerance")? };
    let kind = match b.choice("m_nCollisionMode")? {
        3 => Kind::Particle,
        kind @ 0..=2 => Kind::Planes {
            kind: kind as usize,
            look: if kind == 0 { Look::Down } else { Look::Around },
            point,
            offset,
            again,
            ray: Ray { set: if fixed { TraceSet::Static } else { TraceSet::All }, ignore: None, ..ray },
        },
        _ => Kind::Off,
    };
    let stick = Some(b.attribute("m_nStickOnCollisionField")?).filter(|a| *a != Attribute::UNUSED);
    if stick.is_some_and(|a| a.kind() != AttributeKind::Vector) {
        return Err(BuildError(Reason::Field { field: "m_nStickOnCollisionField".into() }));
    }
    // They keep a particle on an object that moves.
    for field in ["m_nEntityStickDataField", "m_nEntityStickNormalField"] {
        let unset = b.attribute(field)? == Attribute::UNUSED;
        b.expect(field, unset);
    }
    let most = b.float("m_nMaxTracesPerFrame")?;
    Ok(Built::constraint(WorldTrace {
        kind,
        ray,
        world_only,
        confirm: b.float("m_flCollisionConfirmationSpeed")?,
        most: if most == -1.0 { 100.0 } else { most },
        radius: b.float_input("m_flRadiusScale")?,
        bounce: b.float_input("m_flBounceAmount")?,
        slide: b.float_input("m_flSlideAmount")?,
        random: b.float_input("m_flRandomDirScale")?,
        decay: b.bool("m_bDecayBounce")?,
        kill: b.bool("m_bKillonContact")?,
        kill_bounce: b.bool("m_bKillonContactBounce")?,
        min_speed: b.float("m_flMinSpeed")?,
        normal: b.bool("m_bSetNormal")?,
        stick,
        stop: b.float_input("m_flStopSpeed")?,
    }))
}

/// A square of a step that counts as none.
const STILL: f32 = f32::EPSILON;
/// Set in the event states of a particle that met something before.
const COLLIDED: i32 = 0x1_0000;
/// How far a confirming line goes on behind the particle.
const BEYOND: f32 = 64.0;

/// What is in the way of one particle.
#[derive(Debug, Clone, Copy)]
struct Contact {
    fraction: f32,
    /// The part of the step that would go on inside.
    inside: f32,
    normal: Vec3,
    is_world: bool,
}

impl Contact {
    const UP: Contact = Contact { fraction: 0.0, inside: 0.0, normal: [0.0, 0.0, 1.0], is_world: true };

    fn planes(planes: &Planes, start: Vec3, end: Vec3) -> Contact {
        match planes.first(start, end) {
            Some((f, plane)) => Contact { fraction: f, inside: 0.0_f32.max(1.0 - f), normal: plane.normal, is_world: plane.is_world },
            None => Contact { fraction: 2.0, ..Contact::UP },
        }
    }

    fn line(hit: Hit) -> Contact {
        let Hit { fraction, normal, is_world, start_solid, .. } = hit;
        if start_solid {
            return Contact { fraction, is_world, ..Contact::UP };
        }
        let inside = 1.0 - fraction;
        let normal = if fraction == 1.0 { Contact::UP.normal } else { normal };
        Contact { fraction, inside, normal, is_world: is_world || fraction >= 1.0 }
    }
}

fn square([x, y, z]: Vec3) -> f32 {
    z * z + (y * y + x * x)
}

fn length([x, y, z]: Vec3) -> f32 {
    ((z * z + y * y) + x * x).sqrt()
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    let [x, y, z] = math::mul(a, b);
    (z + y) + x
}

/// Four random points inside the unit ball; all are drawn again for as long as one is outside.
fn inside_ball(random: &mut Random) -> [Vec3; 4] {
    let mut draw = || {
        let [x, y, z] = std::array::from_fn(|_| random.four().map(|r| r * 2.0 - 1.0));
        std::array::from_fn(|k| [x[k], y[k], z[k]])
    };
    let far = |[x, y, z]: Vec3| (y * y + x * x) + z * z;
    let mut out: [Vec3; 4] = draw();
    let mut again = out.map(|p| far(p) > 1.0);
    while again.contains(&true) {
        let new: [Vec3; 4] = draw();
        out = std::array::from_fn(|k| if again[k] { new[k] } else { out[k] });
        again = out.map(|p| far(p) >= 1.0);
    }
    out
}

/// A group of four in one step.
struct Four {
    /// The way of the step.
    step: [Vec3; 4],
    direction: [Vec3; 4],
    /// The step made longer by the radius at both ends.
    back: [Vec3; 4],
    ahead: [Vec3; 4],
    contact: [Contact; 4],
    hit: [bool; 4],
}

// `36FE0`
fn tell(cx: &mut StepCx, event: Events, i: usize) {
    if i < cx.particles.len() {
        cx.raise(event, i);
    }
}

impl WorldTrace {
    fn met(&self, cx: &mut StepCx, i: usize) {
        tell(cx, if self.kill { Events::KILLED_ON_COLLISION } else { Events::COLLISION }, i);
        let states = cx.particles.int(Attribute::EVENT_STATES, i);
        if cx.answers(Events::FIRST_COLLISION) && states & COLLIDED == 0 {
            cx.particles.set(Attribute::EVENT_STATES, i, Cell::Int(states | COLLIDED));
            tell(cx, Events::FIRST_COLLISION, i);
        }
    }

    /// Fast particles only stop where a line of their own stops; what it meets is kept (`FFE7A`).
    fn confirm(&self, cx: &StepCx, planes: &mut Planes, four: &mut Four) {
        let mut asked = 0.0;
        for k in 0..4 {
            let (back, ahead) = (four.back[k], four.ahead[k]);
            let [x, y, z] = math::sub(back, ahead);
            // The square over the time, not over its square.
            let fast = self.confirm * self.confirm <= ((x * x + y * y) + z * z) / cx.time.dt;
            if !fast || asked >= self.most || !four.hit[k] {
                continue;
            }
            asked += 1.0;
            let end = math::add(math::scale(four.direction[k], BEYOND), ahead);
            let hit = cx.trace(&Ray { start: back, end, ..self.ray });
            let mut part = 1.0;
            if hit.fraction < 1.0 {
                part = (length(math::sub(back, end)) * hit.fraction) / length([x, y, z]);
                if part < 1.0 {
                    four.contact[k].fraction = part;
                }
                let point = math::add(math::scale(math::sub(end, back), hit.fraction), back);
                planes.add(Plane { point, normal: hit.normal, is_world: hit.is_world });
            }
            four.hit[k] = part < 1.0;
        }
    }

    /// Which way each goes on: a length for the bounce, and what is left of the step for the slide.
    fn bounced(&self, cx: &mut StepCx, four: &Four, bounce: [f32; 4], slide: [f32; 4], random: [f32; 4]) -> [[Vec3; 2]; 4] {
        let mut way: [Vec3; 4] = std::array::from_fn(|k| {
            let (d, n) = (four.direction[k], four.contact[k].normal);
            let along = dot(d, n);
            math::sub(d, math::scale(n, along + along))
        });
        if random.iter().any(|r| *r > 0.0) {
            let to = inside_ball(&mut cx.random);
            way = std::array::from_fn(|k| {
                let v = math::add(math::scale(to[k], random[k]), way[k]);
                math::scale(v, cx.reciprocal.refined_root(square(v)))
            });
        }
        std::array::from_fn(|k| {
            let (step, n) = (four.step[k], four.contact[k].normal);
            let way = if self.decay { math::scale(way[k], length(step)) } else { way[k] };
            let flat = math::sub(step, math::scale(n, dot(step, n)));
            [math::scale(way, bounce[k]), math::scale(flat, slide[k])]
        })
    }
}

impl Constraint for WorldTrace {
    type State = ();

    fn access(&self) -> Access {
        let mut writes = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::EVENT_STATES.set();
        if let Some(a) = self.stick {
            writes |= a.set();
        }
        if self.kill || self.min_speed >= 0.0 {
            writes |= Attribute::LIFETIME.set();
        }
        if self.normal {
            writes |= Attribute::NORMAL.set();
        }
        Access { reads: Attribute::POSITION.set() | Attribute::RADIUS.set(), writes, ..Access::default() }
    }

    fn is_final(&self) -> bool {
        [&self.bounce, &self.slide].into_iter().any(|v| v.literal() != Some(0.0))
    }

    fn enforce(&self, _: &mut (), cx: &mut StepCx) -> bool {
        let mut planes = match &self.kind {
            Kind::Off => return false,
            Kind::Particle => None,
            Kind::Planes { kind, look, point, offset, again, ray } => {
                let mut planes = std::mem::take(cx.planes(*kind));
                planes.refresh(cx, *look, math::add(cx.points.get(*point).position, *offset), *again, ray);
                Some((*kind, planes))
            }
        };
        let (bounces, slides) = (self.bounce.reader(cx), self.slide.reader(cx));
        let (randoms, radii, stops) = (self.random.reader(cx), self.radius.reader(cx), self.stop.reader(cx));
        let dt = cx.time.dt;
        // Whoever listens for hits makes every bounce more than 0.
        let telling = cx.answers(Events::COLLISION);
        let mut met = false;
        for first in (0..cx.particles.lanes()).step_by(4) {
            let at: [usize; 4] = std::array::from_fn(|k| first + k);
            let bounce = at.map(|i| if telling { bounces.at(cx, i) + f32::EPSILON } else { bounces.at(cx, i) });
            let slide = at.map(|i| slides.at(cx, i));
            let random = at.map(|i| randoms.at(cx, i));
            let reach = at.map(|i| (cx.particles.float(Attribute::RADIUS, i) * radii.at(cx, i)) * 0.5);
            let stop = at.map(|i| if self.stick.is_some() { stops.at(cx, i) * dt } else { 0.0 });

            let held = at.map(|i| self.stick.map(|a| cx.particles.vector(a, i)).filter(|p| square(*p) > 0.0));
            for (i, p) in at.into_iter().zip(held) {
                if let Some(p) = p {
                    cx.particles.set_vector(Attribute::POSITION, i, p);
                    cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, p);
                }
            }
            if held.iter().all(Option::is_some) {
                continue;
            }

            let now = at.map(|i| cx.particles.vector(Attribute::POSITION, i));
            let before = at.map(|i| cx.particles.vector(Attribute::PREVIOUS_POSITION, i));
            let step: [Vec3; 4] = std::array::from_fn(|k| math::sub(now[k], before[k]));
            let still = step.map(|d| square(d) <= STILL);
            let direction: [Vec3; 4] = std::array::from_fn(|k| math::scale(step[k], if still[k] { 0.0 } else { cx.reciprocal.root(square(step[k])) }));
            let ahead: [Vec3; 4] = std::array::from_fn(|k| math::add(now[k], math::scale(direction[k], reach[k])));
            let back = std::array::from_fn(|k| math::sub(before[k], math::scale(direction[k], reach[k])));
            let contact: [Contact; 4] = std::array::from_fn(|k| match &planes {
                Some((_, planes)) => Contact::planes(planes, before[k], ahead[k]),
                None if at[k] < cx.particles.len() => Contact::line(cx.trace(&Ray { start: before[k], end: ahead[k], ..self.ray })),
                None => Contact::UP,
            });
            let hit = std::array::from_fn(|k| held[k].is_none() && !still[k] && contact[k].fraction < 1.0 && (contact[k].is_world || !self.world_only));
            if !hit.contains(&true) {
                continue;
            }
            met = true;
            let mut four = Four { step, direction, back, ahead, contact, hit };
            if let Some((_, planes)) = &mut planes {
                self.confirm(cx, planes, &mut four);
            }

            let bounces = (!self.kill || self.kill_bounce) && bounce.iter().chain(&slide).any(|v| *v > 0.0);
            let on = if bounces { self.bounced(cx, &four, bounce, slide, random) } else { [[[0.0; 3]; 2]; 4] };
            for k in (0..4).filter(|k| four.hit[*k]) {
                let (i, contact) = (at[k], four.contact[k]);
                self.met(cx, i);
                let dies = if self.min_speed >= 0.0 { length(step[k]) < self.min_speed * dt } else { self.kill };
                if dies {
                    cx.particles.set_float(Attribute::LIFETIME, i, 0.0);
                }
                let mut place = math::add(math::scale(step[k], contact.fraction), before[k]);
                let mut previous = if self.kill && !cx.answers(Events::KILLED_ON_COLLISION) { place } else { before[k] };
                if bounces {
                    let [bounce, slide] = on[k];
                    place = math::add(math::add(place, math::scale(bounce, contact.inside)), math::scale(slide, contact.inside));
                    previous = math::sub(place, math::add(bounce, slide));
                }
                cx.particles.set_vector(Attribute::POSITION, i, place);
                cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, previous);
                if let Some(a) = self.stick.filter(|_| !self.kill || self.kill_bounce) {
                    if !(stop[k] < 0.0 || square(math::sub(place, previous)) < stop[k] * stop[k]) {
                        continue;
                    }
                    cx.particles.set_vector(a, i, place);
                    tell(cx, Events::COLLISION_STOPPED, i);
                }
                // One that can stick takes the normal only when it does.
                if self.normal {
                    cx.particles.set_vector(Attribute::NORMAL, i, contact.normal);
                }
            }
        }
        if let Some((kind, planes)) = planes {
            *cx.planes(kind) = planes;
        }
        // `FE8CE`: before another constraint moves the particles on.
        cx.tell_raised(&[Events::COLLISION, Events::KILLED_ON_COLLISION, Events::FIRST_COLLISION, Events::COLLISION_STOPPED]);
        met
    }
}
