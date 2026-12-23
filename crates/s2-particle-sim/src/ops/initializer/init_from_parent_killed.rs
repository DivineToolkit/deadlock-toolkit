// Gives new particles a value of the parent's particles that an event is about.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_INIT_InitFromParentKilled", list: List::Initializers, engine: &[0x1610A0, 0x160FF0, 0x161020], notes: &[], build };

/// The number of the attribute nothing uses.
const UNUSED: i32 = 19;

struct FromKilled {
    /// `None` names no attribute.
    field: Option<Attribute>,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let index = b.int("m_nAttributeToCopy")?;
    let field = if index == -1 || index == UNUSED { None } else { Some(b.attribute("m_nAttributeToCopy")?) };
    if let Some(a) = field.filter(|a| a.kind() == AttributeKind::Opaque) {
        return Err(BuildError(Reason::Field { field: format!("m_nAttributeToCopy = {a}") }));
    }
    // Which event it is for is the emitter's concern.
    b.ignore(&["m_nEventType"]);
    Ok(Built::initializer(FromKilled { field }))
}

/// The parent's particle for the `k`th new one, going round the event's list.
fn source(event: &[usize], k: usize) -> Option<usize> {
    event.get(k.checked_rem(event.len())?).copied()
}

impl Initializer for FromKilled {
    type State = ();

    fn access(&self) -> Access {
        let field = self.field.map_or(AttributeSet::EMPTY, Attribute::set);
        Access { reads: field, writes: field, ..Access::default() }
    }

    fn only_for_events(&self) -> bool {
        true
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let Some(field) = self.field.filter(|f| cx.is_pending(*f)) else { return };
        let first = new.start;
        for i in new {
            let Some(from) = source(cx.event(), i - first) else { return };
            let Some(value) = cx.parent().map(|p| p.particles().get(field, from)) else { return };
            cx.particles.set(field, i, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 161190 to 1612F0
    #[test]
    fn goes_round_the_list_of_the_event() {
        let event = [7, 2, 9];
        let taken: Vec<_> = (0..5).map(|k| source(&event, k)).collect();
        assert_eq!(taken, [Some(7), Some(2), Some(9), Some(7), Some(2)]);
    }

    #[test]
    fn nothing_without_an_event() {
        assert_eq!(source(&[], 0), None);
        assert_eq!(source(&[], 3), None);
    }

    #[test]
    fn one_particle_serves_all() {
        assert_eq!(source(&[4], 2), Some(4));
    }
}
