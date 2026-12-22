use s2_particle::typed::VecInput;

use super::kinds::vector_kind_name;
use super::scope::{Scope, Setup};
use super::{FloatReader, FloatValue};
use crate::math::{finite, Vec3};

/// A vector input, ready to evaluate.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorValue {
    kind: Kind,
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    /// A stored vector, or a colour as 0 to 1.
    Literal(Vec3),
    Components(Box<[FloatValue; 3]>),
}

impl From<Vec3> for VectorValue {
    fn from(v: Vec3) -> Self {
        VectorValue { kind: Kind::Literal(v) }
    }
}

impl VectorValue {
    pub(crate) fn new(input: &VecInput, setup: &mut Setup) -> Result<VectorValue, String> {
        let kind = match input {
            VecInput::Literal(v) => Kind::Literal(v.map(finite)),
            VecInput::LiteralColor(c) => Kind::Literal(c.rgb.map(|c| f32::from(c) * (1.0 / 255.0))),
            VecInput::Components(c) => {
                let [x, y, z] = c.as_ref();
                Kind::Components(Box::new([FloatValue::new(x, setup)?, FloatValue::new(y, setup)?, FloatValue::new(z, setup)?]))
            }
            other => return Err(vector_kind_name(other).to_owned()),
        };
        Ok(VectorValue { kind })
    }

    /// The value of an input that is a plain vector.
    pub fn literal(&self) -> Option<Vec3> {
        match &self.kind {
            Kind::Literal(v) => Some(*v),
            Kind::Components(c) => {
                let [x, y, z] = c.as_ref();
                Some([x.literal()?, y.literal()?, z.literal()?])
            }
        }
    }

    /// The value for the system as a whole.
    pub fn collection(&self, cx: &mut impl Scope) -> Vec3 {
        match &self.kind {
            Kind::Literal(v) => *v,
            Kind::Components(c) => c.each_ref().map(|f| f.collection(cx)),
        }
    }

    /// Starts reading at particle `first`. The engine always sets vectors up to the last particle (`BFFF0`).
    pub fn reader(&self, cx: &mut impl Scope, first: usize) -> VectorReader<'_> {
        VectorReader(match &self.kind {
            Kind::Literal(v) => Reading::Same(*v),
            Kind::Components(c) => Reading::Components(c.each_ref().map(|f| f.reader(cx, first..usize::MAX))),
        })
    }
}

/// Reads a vector input for one particle after another, in index order: some kinds draw on the way.
#[derive(Debug, Clone)]
pub struct VectorReader<'v>(Reading<'v>);

#[derive(Debug, Clone)]
enum Reading<'v> {
    Same(Vec3),
    Components([FloatReader<'v>; 3]),
}

impl VectorReader<'_> {
    pub fn at(&mut self, cx: &mut impl Scope, i: usize) -> Vec3 {
        match &self.0 {
            Reading::Same(v) => *v,
            Reading::Components(c) => c.each_ref().map(|f| f.at(cx, i)),
        }
    }
}
