use s2_particle::typed::VecInput;

use super::kinds::vector_kind_name;
use super::{FloatReader, FloatValue};
use crate::attribute::AttributeSet;
use crate::math::{finite, Vec3};
use crate::random::Random;
use crate::store::Particles;

/// A vector input, ready to evaluate.
#[derive(Debug, Clone, PartialEq)]
pub enum VectorValue {
    /// A stored vector, or a colour as 0 to 1.
    Literal(Vec3),
    Components(Box<[FloatValue; 3]>),
}

impl VectorValue {
    pub(crate) fn new(input: &VecInput, slot: &mut usize) -> Result<VectorValue, String> {
        match input {
            VecInput::Literal(v) => Ok(VectorValue::Literal(v.map(finite))),
            VecInput::LiteralColor(c) => Ok(VectorValue::Literal(c.rgb.map(|c| f32::from(c) / 255.0))),
            VecInput::Components(c) => {
                let [x, y, z] = c.as_ref();
                Ok(VectorValue::Components(Box::new([FloatValue::new(x, slot)?, FloatValue::new(y, slot)?, FloatValue::new(z, slot)?])))
            }
            other => Err(vector_kind_name(other).to_owned()),
        }
    }

    pub fn literal(&self) -> Option<Vec3> {
        match self {
            VectorValue::Literal(v) => Some(*v),
            VectorValue::Components(c) => {
                let [x, y, z] = c.as_ref();
                Some([x.literal()?, y.literal()?, z.literal()?])
            }
        }
    }

    pub fn reads(&self) -> AttributeSet {
        match self {
            VectorValue::Literal(_) => AttributeSet::EMPTY,
            VectorValue::Components(c) => c.iter().fold(AttributeSet::EMPTY, |s, f| s | f.reads()),
        }
    }

    /// The value for the system as a whole.
    pub fn collection(&self, random: &mut Random) -> Vec3 {
        match self {
            VectorValue::Literal(v) => *v,
            VectorValue::Components(c) => c.each_ref().map(|f| f.collection(random)),
        }
    }

    pub fn reader(&self, random: &mut Random, first: usize) -> VectorReader<'_> {
        match self {
            VectorValue::Literal(v) => VectorReader::Literal(*v),
            VectorValue::Components(c) => VectorReader::Components(c.each_ref().map(|f| f.reader(random, first))),
        }
    }
}

/// Reads a vector input for one particle after another, in index order.
#[derive(Debug, Clone)]
pub enum VectorReader<'v> {
    Literal(Vec3),
    Components([FloatReader<'v>; 3]),
}

impl VectorReader<'_> {
    pub fn at(&mut self, random: &mut Random, particles: &Particles, i: usize) -> Vec3 {
        match self {
            VectorReader::Literal(v) => *v,
            VectorReader::Components(c) => c.each_mut().map(|f| f.at(random, particles, i)),
        }
    }
}
