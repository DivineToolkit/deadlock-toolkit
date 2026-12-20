//! The engine's particle classes and enums, generated from a schema dump (feature `schema`).
//!
//! Regenerate after a game update with `cargo run -p s2-particle --example gen-schema -- <GameTracking-Deadlock clone>`.

#[rustfmt::skip]
mod table;

use crate::List;

/// A field's declared type, as the schema names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Type {
    Bool,
    Int32,
    UInt32,
    UInt16,
    Float32,
    /// A one-bit `bitfield:1` member; stored as a bool.
    Bitfield,
    /// `ParticleAttributeIndex_t`: a boxed int naming a particle attribute.
    AttributeIndex,
    Vector,
    QAngle,
    /// Red, green, blue and alpha in 0 to 255; stored as 3 or 4 ints.
    Color,
    /// `CUtlString`, `CUtlSymbolLarge` and other unbounded strings.
    String,
    /// `char[N]`: at most `N - 1` bytes.
    FixedString(u16),
    /// A reference to another resource (`CStrongHandle<InfoForResourceTypeX>`), named by its info type.
    Resource(&'static str),
    Enum(&'static str),
    /// A float input class: `CPerParticleFloatInput`, `CParticleCollectionFloatInput` and the others.
    FloatInput(&'static str),
    /// A vector input class.
    VecInput(&'static str),
    TransformInput,
    ModelInput,
    /// `CParticleNamedValueRef`, stored as a string.
    NamedValueRef,
    /// `CPiecewiseCurve`; not a schema class.
    Curve,
    /// `CColorGradient`; not a schema class.
    Gradient,
    /// An embedded instance of a class in the table.
    Class(&'static str),
    /// `CUtlVector` or `CUtlLeanVector` of the inner type.
    Vec(&'static Type),
    /// A pointer to a class; polymorphic ones carry `_class`.
    Pointer(&'static str),
    /// A type the table does not model, as the dump spells it.
    Other(&'static str),
}

impl Type {
    /// The extension a resource of this info type has.
    pub fn resource_extension(self) -> Option<&'static str> {
        let Type::Resource(info) = self else { return None };
        Some(match info {
            "InfoForResourceTypeCTextureBase" => "vtex",
            "InfoForResourceTypeCModel" => "vmdl",
            "InfoForResourceTypeIMaterial2" => "vmat",
            "InfoForResourceTypeIParticleSystemDefinition" => "vpcf",
            "InfoForResourceTypeIParticleSnapshot" => "vsnap",
            "InfoForResourceTypeCPostProcessingResource" => "vpost",
            _ => return None,
        })
    }
}

/// A default from the dump: the value a default-constructed instance saves, as a difference from the type's own default.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DefaultValue {
    Number(f64),
    Bool(bool),
    /// A string or an enum value name.
    Str(&'static str),
    Numbers(&'static [f64]),
    /// Members of an embedded class that differ from that class's defaults.
    Members(&'static [(&'static str, DefaultValue)]),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Field {
    pub name: &'static str,
    pub ty: Type,
    /// The dump's `// = x`; `None` is the type's own default when [`Class::dump_defaults`] holds, else unknown.
    pub default: Option<DefaultValue>,
    pub min_version: Option<i32>,
    pub max_version: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Class {
    pub name: &'static str,
    pub parent: Option<&'static str>,
    /// The function list whose base the class derives from.
    pub list: Option<List>,
    /// The fields the class declares, without inherited ones.
    pub fields: &'static [Field],
    /// `MParticleMinVersion` / `MParticleMaxVersion`: behavior versions outside these drop the function on load.
    pub min_version: Option<i32>,
    pub max_version: Option<i32>,
    /// `MParticleReplacementOp`: the class that replaces this one in newer behavior versions.
    pub replacement: Option<&'static str>,
    /// `MObsoleteParticleFunction`.
    pub obsolete: bool,
    /// `MGPUParticleFunction`: allowed in a GPU system.
    pub gpu: bool,
    /// Whether the dump's defaults for the declared fields come from an instance: false for bases it could not create,
    /// whose fields then have no known default.
    pub dump_defaults: bool,
}

impl Class {
    /// A function class: in a list, and not one of the list base classes.
    pub fn is_function(&self) -> bool {
        self.list.is_some() && List::from_base(self.name).is_none() && self.name != "CParticleFunction"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Enum {
    pub name: &'static str,
    /// Names and values in declaration order.
    pub values: &'static [(&'static str, i64)],
}

impl Enum {
    pub fn value(&self, name: &str) -> Option<i64> {
        self.values.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
    }

    /// The first name with this value.
    pub fn name_of(&self, value: i64) -> Option<&'static str> {
        self.values.iter().find(|(_, v)| *v == value).map(|(n, _)| *n)
    }
}

/// The class and enum tables of one game build.
#[derive(Debug, Clone, Copy)]
pub struct Schema {
    /// The game build (`ClientVersion`) the dump came from.
    pub build: u32,
    /// Sorted by name.
    pub classes: &'static [Class],
    /// Sorted by name.
    pub enums: &'static [Enum],
}

/// The game build (`ClientVersion`) the drift tests last passed on with this table; they fail on any other build
/// until checked again and this is moved on.
pub const VERIFIED_GAME_BUILD: u32 = 6913;

/// The table generated into this crate.
pub fn schema() -> &'static Schema {
    &table::SCHEMA
}

impl Schema {
    pub fn class(&self, name: &str) -> Option<&'static Class> {
        self.classes.binary_search_by(|c| c.name.cmp(name)).ok().and_then(|i| self.classes.get(i))
    }

    pub fn enum_named(&self, name: &str) -> Option<&'static Enum> {
        self.enums.binary_search_by(|e| e.name.cmp(name)).ok().and_then(|i| self.enums.get(i))
    }

    /// The class and its bases, the class first; stops at a missing base or after 64 steps.
    pub fn chain(&self, name: &str) -> Vec<&'static Class> {
        let mut out = Vec::new();
        let mut next = self.class(name);
        while let Some(c) = next {
            if out.len() == 64 {
                break;
            }
            out.push(c);
            next = c.parent.and_then(|p| self.class(p));
        }
        out
    }

    /// A field of the class or of a base, with the class that declares it.
    pub fn field(&self, class: &str, field: &str) -> Option<(&'static Class, &'static Field)> {
        self.chain(class).into_iter().find_map(|c| c.fields.iter().find(|f| f.name == field).map(|f| (c, f)))
    }

    /// Every field of the class, bases first, each with its declaring class.
    pub fn fields(&self, class: &str) -> Vec<(&'static Class, &'static Field)> {
        let mut chain = self.chain(class);
        chain.reverse();
        chain.into_iter().flat_map(|c| c.fields.iter().map(move |f| (c, f))).collect()
    }

    /// Whether `class` is `base` or derives from it.
    pub fn derives_from(&self, class: &str, base: &str) -> bool {
        self.chain(class).iter().any(|c| c.name == base)
    }
}

#[cfg(test)]
mod tests;
