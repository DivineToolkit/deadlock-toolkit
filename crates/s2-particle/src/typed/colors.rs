//! Every colour a system draws with, found by schema type and by what a function writes, to recolour in place.

use std::collections::HashMap;

use s2_kv3::{Node, NodeRef, Path, Seg, Val, Value as Kv};

use super::{Color, ObjectRef, Value, ValueError, VecInput};
use crate::schema::{schema, Type};
use crate::{ParticleFile, System};

/// `PARTICLE_ATTRIBUTE_TINT_RGB`: the attribute colour functions write (their dump default output field).
pub const TINT_RGB: i64 = 6;

/// A colour as stored: 0 to 255 integers, or a 0 to 1 vector.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColorValue {
    Bytes(Color),
    Unit([f64; 3]),
}

/// One stored colour: where its node is and the field it belongs to.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorSite {
    /// The node holding the components, from the root.
    pub path: Path,
    /// The class and field of the object the colour is set on.
    pub class: &'static str,
    pub field: &'static str,
    pub value: ColorValue,
}

/// A vector field that holds a 0 to 1 colour: a colour scale or blend (named so), or what a function writes into
/// the tint attribute.
fn unit_field(field: &str, tint: bool) -> bool {
    field.contains("Color") || tint && (field == "m_InputValue" || field.starts_with("m_vecOutput") || field.starts_with("m_vOutput"))
}

/// Whether a function writes the tint attribute: its output field, stored or by default, is `TINT_RGB`.
fn writes_tint(o: &ObjectRef<'_>) -> bool {
    ["m_nOutputField", "m_nFieldOutput"].iter().any(|k| matches!(o.effective(k).ok().and_then(|e| e.value().cloned()), Some(Value::Int(TINT_RGB))))
}

fn vector(n: NodeRef<'_>) -> Option<[f64; 3]> {
    let v: Vec<f64> = n.items().map(|i| i.as_f64()).collect::<Option<_>>()?;
    v.try_into().ok()
}

fn sites(o: ObjectRef<'_>, at: &Path, tint: bool, out: &mut Vec<ColorSite>) {
    let lists = o.class().name == crate::DEFINITION_CLASS;
    // Once per key: an object reached again through each copy of a key makes the work exponential in the nesting.
    for (k, n) in o.found() {
        if lists && crate::List::from_key(k).is_some() {
            continue;
        }
        let Some((_, field)) = schema().field(o.class().name, k) else { continue };
        let path = at.clone().key(k);
        let site = |path: Path, value| ColorSite { path, class: o.class().name, field: field.name, value };
        let stops = |g: &super::Gradient, base: Path, out: &mut Vec<ColorSite>| {
            for (i, s) in g.stops.iter().enumerate() {
                out.push(site(base.clone().key("m_Stops").index(i).key("m_Color"), ColorValue::Bytes(s.color)));
            }
        };
        // Objects and lists are walked below, not read whole at every level.
        let value = match field.ty {
            Type::Color | Type::Gradient | Type::VecInput(_) => Value::read(field.ty, n).ok(),
            _ => None,
        };
        match (field.ty, value) {
            (Type::Color, Some(Value::Color(c))) => out.push(site(path, ColorValue::Bytes(c))),
            // A texture layer draws its gradient only in place of its texture.
            (Type::Gradient, Some(Value::Gradient(g)))
                if !matches!(o.effective("m_bReplaceTextureWithGradient").ok().and_then(|e| e.value().cloned()), Some(Value::Bool(false))) =>
            {
                stops(&g, path, out);
            }
            (Type::VecInput(_), Some(Value::VecInput(v))) => {
                let table = matches!(n.value, Val::Object(_));
                match v {
                    VecInput::LiteralColor(c) if table => out.push(site(path.key("m_LiteralColor"), ColorValue::Bytes(c))),
                    VecInput::Gradient { gradient, .. } => stops(&gradient, path.key("m_Gradient"), out),
                    VecInput::Literal(v) if unit_field(k, tint) => out.push(site(if table { path.key("m_vLiteralValue") } else { path }, ColorValue::Unit(v))),
                    VecInput::Random { min, max } if unit_field(k, tint) => {
                        out.push(site(path.clone().key("m_vRandomMin"), ColorValue::Unit(min)));
                        out.push(site(path.key("m_vRandomMax"), ColorValue::Unit(max)));
                    }
                    _ => {}
                }
            }
            (Type::Vector, _) if unit_field(k, tint) => {
                if let Some(v) = vector(n) {
                    out.push(site(path, ColorValue::Unit(v)));
                }
            }
            (Type::Class(_), _) => {
                if let Ok(inner) = o.object(k) {
                    sites(inner, &path, false, out);
                }
            }
            (Type::Vec(inner), _) if matches!(*inner, Type::Class(_) | Type::Pointer(_)) => {
                if let Ok(items) = o.objects(k) {
                    let indices = n.items().enumerate().filter(|(_, i)| !matches!(i.value, Val::None)).map(|(i, _)| i);
                    for (item, i) in items.into_iter().zip(indices) {
                        sites(item, &path.clone().index(i), false, out);
                    }
                }
            }
            _ => {}
        }
    }
}

impl System<'_> {
    /// Every colour the system draws with, in document order: colour fields, literal colour inputs and gradient stops
    /// (0 to 255), colour scales and blends and the vectors functions write into the tint attribute (0 to 1). An
    /// error when the file is not in the current format.
    pub fn colors(&self) -> Result<Vec<ColorSite>, ValueError> {
        let mut out = Vec::new();
        sites(self.typed()?, &Path::root(), false, &mut out);
        for f in self.all_functions() {
            let o = f.typed()?;
            sites(o, &f.path(), writes_tint(&o), &mut out);
        }
        Ok(out)
    }
}

#[cfg(test)]
thread_local! {
    /// Object members looked at and objects made to reach a site.
    pub(super) static STEPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub(super) fn step() {
    #[cfg(test)]
    STEPS.with(|s| s.set(s.get() + 1));
}

/// What `set_color` needs of every site: one scan finds it, and it holds until another edit.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ColorIndex(HashMap<Path, Site>);

#[derive(Debug, Clone, PartialEq)]
struct Site {
    /// Positions of the path's members and items; `None` when the file does not store the node.
    at: Option<Vec<usize>>,
    field: &'static str,
    value: ColorValue,
}

/// Where each member of the objects passed through sits, so none is searched twice.
type Seen<'a> = HashMap<*const (String, Node), HashMap<&'a str, usize>>;

fn positions<'a>(mut v: &'a Val, segs: &[Seg], seen: &mut Seen<'a>) -> Option<Vec<usize>> {
    segs.iter()
        .map(|seg| {
            let (i, next) = match (seg, v) {
                (Seg::Key(k), Val::Object(m)) => {
                    let keys = seen.entry(m.as_ptr()).or_insert_with(|| {
                        let mut keys = HashMap::new();
                        for (i, (name, _)) in m.iter().enumerate() {
                            step();
                            keys.entry(name.as_str()).or_insert(i);
                        }
                        keys
                    });
                    let i = *keys.get(k.as_str())?;
                    (i, &m.get(i)?.1.value)
                }
                (Seg::Index(i), Val::Array(a)) => (*i, &a.get(*i)?.value),
                (Seg::Index(i), Val::Typed(t)) => (*i, t.items.get(*i)?),
                _ => return None,
            };
            v = next;
            Some(i)
        })
        .collect()
}

/// The object member the positions lead to.
fn member_at<'a>(v: &'a mut Val, at: &[usize]) -> Option<&'a mut Node> {
    let (&i, rest) = at.split_first()?;
    match v {
        Val::Object(m) => {
            let (_, n) = m.get_mut(i)?;
            if rest.is_empty() {
                Some(n)
            } else {
                member_at(&mut n.value, rest)
            }
        }
        Val::Array(a) => member_at(&mut a.get_mut(i)?.value, rest),
        Val::Typed(t) => member_at(t.items.get_mut(i)?, rest),
        _ => None,
    }
}

impl ColorIndex {
    pub(super) fn build(file: &ParticleFile) -> Result<ColorIndex, ValueError> {
        let root = &file.document().root.value;
        let mut seen = Seen::new();
        // No path comes twice: a site is reached through first copies only.
        let site = |s: ColorSite| {
            let at = positions(root, s.path.segs(), &mut seen);
            (s.path, Site { at, field: s.field, value: s.value })
        };
        Ok(ColorIndex(file.system().colors()?.into_iter().map(site).collect()))
    }
}

impl ParticleFile {
    /// Sets one colour found by [`System::colors`], keeping its form: integers stay three components while alpha is
    /// 255 and the site stored three, a unit colour stays three numbers. Refuses a path that is not a colour site and
    /// a value of the other kind. Nothing changes when the colour already reads as the value.
    ///
    /// The first call finds every site and keeps the list with the file until another edit; it takes about the
    /// memory of the sites [`System::colors`] gives, and a clone copies it.
    pub fn set_color(&mut self, path: &Path, value: ColorValue) -> Result<(), ValueError> {
        let mut index = match self.color_index.take() {
            Some(index) => index,
            None => ColorIndex::build(self)?,
        };
        let result = self.set_site(&mut index, path, value);
        self.color_index = Some(index);
        result
    }

    fn set_site(&mut self, index: &mut ColorIndex, path: &Path, value: ColorValue) -> Result<(), ValueError> {
        let site = index.0.get_mut(path).ok_or_else(|| ValueError::NotAnObject(format!("{path} (not a colour)")))?;
        let stored = match (site.value, value) {
            (ColorValue::Bytes(old), ColorValue::Bytes(c)) if old == c => return Ok(()),
            (ColorValue::Bytes(old), ColorValue::Bytes(c)) => {
                let alpha = (old.alpha.is_some() || c.a() != 255).then_some(c.a());
                ColorValue::Bytes(Color { rgb: c.rgb, alpha })
            }
            (ColorValue::Unit(old), ColorValue::Unit(v)) if old == v => return Ok(()),
            (ColorValue::Unit(_), ColorValue::Unit(v)) => ColorValue::Unit(v),
            _ => return Err(ValueError::WrongType { field: site.field, ty: Type::Color, wanted: "a colour of the stored kind" }),
        };
        let kv = match stored {
            ColorValue::Bytes(c) => Kv::Array(c.rgb.iter().copied().chain(c.alpha).map(|x| Kv::Int(i64::from(x))).collect()),
            ColorValue::Unit(v) => Kv::Array(v.iter().map(|x| Kv::Double(*x)).collect()),
        };
        let node = super::kv::build(&kv, self.kv3_version())?;
        // `document_mut` drops the index; the one held here goes back after.
        let root = &mut self.document_mut().root.value;
        let target = site.at.as_deref().and_then(|at| member_at(root, at)).ok_or_else(|| ValueError::NotAnObject(path.to_string()))?;
        *target = node;
        site.value = stored;
        Ok(())
    }
}
