//! Which random integer each input of a function gets: the engine draws one per constant random input when it creates an
//! effect, in the order the class registers its inputs (its slot 10).

use std::collections::BTreeMap;

use s2_particle::typed::{ObjectRef, Value};

use crate::value::constant_draws;

/// `Class: field field`, the fields as the class registers them; `[]` stands for each object of a list. Classes not
/// listed have only the strength.
///
/// `~` is an input no file can set: always random (`358EC0`), or with `~low/high/exponent` that of an old class the engine
/// loads as `C_INIT_InitFloat`, random when the ends differ or the file has the exponent, 1 too.
const ORDER: &str = include_str!("input_order.txt");

/// The inputs of a class in the engine's order.
pub(crate) fn order(class: &str) -> impl Iterator<Item = &'static str> {
    let fields = ORDER.lines().find_map(|l| l.strip_prefix(class)?.strip_prefix(": "));
    fields.unwrap_or("m_flOpStrength").split(' ')
}

/// The first integer of each input of one function, by path.
#[derive(Debug, Clone, Default)]
pub(crate) struct Slots {
    first: BTreeMap<String, usize>,
    /// Whether an input no file can set is random, for which the particles need ids.
    pub(crate) hidden: bool,
}

impl Slots {
    /// Gives the inputs of a function their integers from `next` on.
    pub(crate) fn assign(object: ObjectRef<'_>, next: &mut usize) -> Slots {
        let mut slots = Slots::default();
        slots.add(object, "", &order(object.class().name).collect::<Vec<_>>(), next);
        slots
    }

    pub(crate) fn of(&self, path: &str) -> Option<usize> {
        self.first.get(path).copied()
    }

    fn add(&mut self, object: ObjectRef<'_>, at: &str, fields: &[&str], next: &mut usize) {
        let head = |f: &str| f.split_once('.').map_or(String::new(), |(h, _)| h.to_owned());
        for group in fields.chunk_by(|a, b| a.contains('.') && head(a) == head(b)) {
            let Some(first) = group.first() else { continue };
            if let Some(ends) = first.strip_prefix('~') {
                let random = is_random(object, ends);
                self.hidden |= random;
                *next += usize::from(random);
                continue;
            }
            let Some((name, _)) = first.split_once('.') else {
                self.first.insert(format!("{at}{first}"), *next);
                *next += object.effective(first).ok().and_then(|v| v.value().map(constant_draws)).unwrap_or(0);
                continue;
            };
            let inner: Vec<&str> = group.iter().filter_map(|f| f.split_once('.')).map(|(_, f)| f).collect();
            if let Some(list) = name.strip_suffix("[]") {
                let most = if list == "m_vecTexturesInput" { 5 } else { usize::MAX };
                for (i, o) in object.objects(list).into_iter().flatten().enumerate().filter(|(_, o)| is_used(*o)).take(most) {
                    self.add(o, &format!("{at}{list}[{i}]."), &inner, next);
                }
            } else if let Ok(o) = object.object(name) {
                self.add(o, &format!("{at}{name}."), &inner, next);
            }
        }
    }
}

fn is_random(object: ObjectRef<'_>, ends: &str) -> bool {
    let [low, high, exponent] = ends.split('/').collect::<Vec<_>>()[..] else { return true };
    let number = |f: &str| match object.effective(f).ok().and_then(|v| v.value().cloned()) {
        Some(Value::Float(v)) => v,
        Some(Value::Int(v)) => v as f64,
        _ if f == "m_flDegreesMax" => 360.0,
        _ => 0.0,
    };
    object.get(exponent).is_ok_and(|v| v.is_some()) || number(low) != number(high)
}

/// Whether a class goes through this object of a list: a sprite's textures only when they show (`2CD270`).
fn is_used(o: ObjectRef<'_>) -> bool {
    if o.class().name != "TextureGroup_t" {
        return true;
    }
    let is = |field| matches!(o.effective(field).ok().and_then(|v| v.value().cloned()), Some(Value::Bool(true)));
    let named = matches!(o.effective("m_hTexture").ok().and_then(|v| v.value().cloned()), Some(Value::Resource(s)) if !s.is_empty());
    let kind = matches!(o.effective("m_nTextureType").ok().and_then(|v| v.value().cloned()), Some(Value::Enum(e)) if e.value < 5);
    is("m_bEnabled") && (named || is("m_bReplaceTextureWithGradient")) && kind
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use s2_particle::schema::{schema, Type};

    use super::*;

    /// The inputs a class has, by path.
    fn inputs(class: &str, at: &str, out: &mut BTreeSet<String>) {
        for (_, f) in schema().fields(class) {
            match f.ty {
                Type::FloatInput(_) | Type::VecInput(_) => drop(out.insert(format!("{at}{}", f.name))),
                Type::Class(c) if schema().class(c).is_some() => inputs(c, &format!("{at}{}.", f.name), out),
                Type::Vec(Type::Class(c)) if schema().class(c).is_some() => inputs(c, &format!("{at}{}[].", f.name), out),
                _ => {}
            }
        }
    }

    #[test]
    fn every_input_of_every_class_has_its_place() {
        let mut listed = 0;
        // The base classes are never in a file.
        for class in schema().classes.iter().filter(|c| c.name.starts_with("C_") || c.name.starts_with("CGeneral")) {
            let mut has = BTreeSet::new();
            inputs(class.name, "", &mut has);
            let is_input = |f: &&str| !matches!(schema().field(class.name, f), Some((_, f)) if matches!(f.ty, Type::TransformInput | Type::ModelInput));
            let order: Vec<&str> = order(class.name).filter(|f| !f.starts_with('~')).filter(is_input).collect();
            assert_eq!(order.len(), has.len(), "{}: {order:?} {has:?}", class.name);
            assert_eq!(order.into_iter().map(str::to_owned).collect::<BTreeSet<_>>(), has, "{}", class.name);
            listed += usize::from(ORDER.contains(&format!("{}: ", class.name)));
        }
        assert_eq!(listed, ORDER.lines().count());
    }
}
