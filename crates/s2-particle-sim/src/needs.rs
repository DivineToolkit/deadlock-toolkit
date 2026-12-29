//! The control points an effect takes from outside, and those a new child would find.

use s2_kv3::Path;
use s2_particle::List;

use crate::effect::Effect;
use crate::program::Program;
use crate::report::State;
use crate::start::Parts;
use crate::usage::{PointKind, PointUse};

/// One field that reads a control point from outside.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct NeedUse {
    /// Position in [`Effect::systems`].
    pub system: usize,
    /// `None` for a field of the system itself.
    pub function: Option<Path>,
    pub field: String,
    /// What the field takes the point for; only the part that is missing, when the effect sets the other of a place.
    pub kind: PointKind,
    /// 0 to 2 when it reads only one number.
    pub component: Option<usize>,
    /// The effect also sets the point, but not surely before this reads it: late, once, for a time, or from what it was.
    pub also_set: bool,
}

/// A control point an effect reads and does not surely set first.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Need {
    pub point: usize,
    pub uses: Vec<NeedUse>,
}

impl Need {
    /// Whether nothing in the effect ever sets it for some use: without a value from outside it stays at 0.
    pub fn is_open(&self) -> bool {
        self.uses.iter().any(|u| !u.also_set)
    }

    /// Whether every use takes numbers from it, such as a radius or a color, so that a fixed value can stand for it.
    pub fn is_value(&self) -> bool {
        self.uses.iter().all(|u| !u.kind.is_place() && !matches!(u.kind, PointKind::Snapshot | PointKind::Model))
    }

    /// Which of its three numbers are read.
    pub fn components(&self) -> [bool; 3] {
        let mut all = [false; 3];
        for u in &self.uses {
            match u.component {
                Some(c) => all.iter_mut().skip(c).take(1).for_each(|a| *a = true),
                None => all = [true; 3],
            }
        }
        all
    }
}

/// A control point a system or one above it sets for a child.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Given {
    pub point: usize,
    pub component: Option<usize>,
    pub kind: PointKind,
    /// Who sets it: position in [`Effect::systems`], and the function, `None` for the system itself.
    pub system: usize,
    pub function: Option<Path>,
    /// Set for children only, by their group; the parent keeps its own.
    pub for_children: bool,
    /// Set from the first frame on and never off.
    pub surely: bool,
}

/// What of a point is set so far.
#[derive(Debug, Clone, Copy, Default)]
struct Set {
    surely: Parts,
    at_all: Parts,
}

type Points = [Set; crate::point::POINTS];

/// What of the points of a system is set when its functions run.
struct Seen {
    /// After those of the step before emission.
    now: Points,
    /// When it answers its parent, which can be before them.
    told: Points,
}

/// Whether the function runs when the system answers an event of its parent's particles.
fn is_told(p: &Program, f: Option<usize>) -> bool {
    let Some(place) = f.and_then(|i| p.report().functions.get(i)).map(|f| f.place()) else { return false };
    let Some(f) = p.functions.iter().find(|x| (x.list, x.index) == place) else { return false };
    match f.list {
        List::Emitters => !f.events().is_empty(),
        List::Initializers => p.functions.iter().any(|e| !e.events().is_empty() && (f.emitter == -1 || f.emitter == e.emitter)),
        _ => false,
    }
}

/// The uses of control points by what the engine runs, with the function's place in the report and whether what it sets is
/// there before anything else reads it.
fn uses(p: &Program) -> impl Iterator<Item = (Option<usize>, &PointUse, bool)> {
    let r = p.report();
    let own = r.points.iter().map(|u| (None, u, true));
    let functions = r.functions.iter().enumerate().filter(|(_, f)| f.runs());
    own.chain(functions.flat_map(|(i, f)| {
        let first = p.functions.iter().find(|x| (x.list, x.index) == f.place()).is_some_and(|x| x.list == List::PreEmission && x.gate.is_always_on());
        // What a class this crate lacks does is not known well enough.
        let first = first && !matches!(f.state, State::Missing(_));
        f.points.iter().map(move |u| (Some(i), u, first && u.steady && !u.reads))
    }))
}

fn path(p: &Program, i: Option<usize>) -> Option<Path> {
    p.report().functions.get(i?).map(|f| f.path.clone())
}

impl Effect {
    /// Every control point the effect reads and does not surely set before: what the game's code, the file's
    /// configuration or, for a child, the systems above must give. By number. Points not listed can hold anything.
    ///
    /// In its first frame a point still goes from what it was before to where the effect sets it.
    /// A system that answers an event of its parent's particles emits during the parent's step, before it sets its own points
    /// (`36FE0`): for that they hold what they were given last.
    /// The configurations do not count: only that of the topmost file is used in the game.
    pub fn needs(&self) -> Vec<Need> {
        let mut all: Vec<Need> = Vec::new();
        let mut set: Vec<Seen> = Vec::with_capacity(self.systems().len());
        for (i, s) in self.systems().iter().enumerate() {
            let p = &*s.program;
            let Seen { mut now, told } = self.set_above(i, &set);
            // What the system sets later in the frame also counts, but not as surely there.
            let mut later = now;
            for (_, u, _) in uses(p).filter(|(_, u, _)| u.sets && !u.of_children) {
                later.iter_mut().skip(u.point).take(1).for_each(|s| s.at_all.add(u));
            }
            for (f, u, first) in uses(p).filter(|(_, u, _)| !u.of_children) {
                let (Some(now), Some(told), Some(later)) = (now.get_mut(u.point), told.get(u.point), later.get(u.point)) else { continue };
                let seen = if is_told(p, f) { told } else { &*now };
                if let Some(kind) = seen.surely.missing(u).filter(|_| u.reads) {
                    let also_set = later.at_all.cover(u);
                    let new = NeedUse { system: i, function: path(p, f), field: u.field.clone(), kind, component: u.component, also_set };
                    match all.iter_mut().find(|n| n.point == u.point) {
                        Some(n) => n.uses.push(new),
                        None => all.push(Need { point: u.point, uses: vec![new] }),
                    }
                }
                if u.sets && first {
                    now.surely.add(u);
                }
            }
            for (own, later) in now.iter_mut().zip(&later) {
                own.at_all = later.at_all;
            }
            set.push(Seen { now, told });
        }
        all.sort_by_key(|n| n.point);
        all
    }

    /// What system `i` has from those above when it starts a frame.
    fn set_above(&self, i: usize, set: &[Seen]) -> Seen {
        let none = [Set::default(); crate::point::POINTS];
        let above = self.systems().get(i).and_then(|s| s.parent).and_then(|p| Some((self.systems().get(p)?, set.get(p)?)));
        let Some((above, given)) = above else { return Seen { now: none, told: none } };
        let mut points = given.now;
        for (_, u, first) in uses(&above.program).filter(|(_, u, _)| u.of_children && u.sets) {
            if self.reaches(i, u) {
                points.iter_mut().skip(u.point).take(1).for_each(|s| {
                    s.at_all.add(u);
                    if first {
                        s.surely.add(u);
                    }
                });
            }
        }
        // One that answers its own parent tells of what it makes then.
        Seen { told: if above.program.events.is_empty() { points } else { given.told }, now: points }
    }

    /// Whether what the parent sets for its children is for child `i`.
    fn reaches(&self, i: usize, u: &PointUse) -> bool {
        let Some(s) = self.systems().get(i) else { return false };
        let in_group = |g: i32| u.group.is_none_or(|of| of == g);
        let before = self.systems().iter().take(i).filter(|c| c.parent == s.parent && in_group(c.program.definition().group)).count();
        in_group(s.program.definition().group) && u.at_most.is_none_or(|n| before < n)
    }

    /// The control points a new last child of system `i` would have set for it, when it is in this group: by the functions
    /// that steer the group, by the system itself and by those above. By number.
    pub fn given(&self, i: usize, group: i32) -> Vec<Given> {
        let mut all = Vec::new();
        let (mut at, mut below) = (Some(i), None);
        while let Some((system, s)) = at.and_then(|i| Some((i, self.systems().get(i)?))) {
            for (f, u, surely) in uses(&s.program).filter(|(_, u, _)| u.sets) {
                let reaches = !u.of_children
                    || match below {
                        Some(child) => self.reaches(child, u),
                        None => {
                            let there = self.systems().iter().filter(|c| c.parent == Some(i) && c.program.definition().group == group).count();
                            u.group.is_none_or(|g| g == group) && u.at_most.is_none_or(|n| there < n)
                        }
                    };
                if reaches {
                    let function = path(&s.program, f);
                    all.push(Given { point: u.point, component: u.component, kind: u.kind, system, function, for_children: u.of_children, surely });
                }
            }
            (at, below) = (s.parent, Some(system));
        }
        all.sort_by_key(|g| g.point);
        all
    }
}
