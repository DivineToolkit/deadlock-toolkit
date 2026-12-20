//! The lists of `MaterialResourceData_t` and the values their items hold.

use std::cmp::Ordering;
use std::fmt;

/// One of the material's lists, in the order DATA stores them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Kind {
    /// `m_intParams`: shader features (`F_*`) and int variables.
    Int,
    /// `m_floatParams`.
    Float,
    /// `m_vectorParams`: four floats.
    Vector,
    /// `m_textureParams`: a `.vtex` path.
    Texture,
    /// `m_dynamicParams`: compiled expression bytes.
    Dynamic,
    /// `m_dynamicTextureParams`: an expression that yields a texture.
    DynamicTexture,
    /// `m_intAttributes`.
    IntAttribute,
    /// `m_floatAttributes`.
    FloatAttribute,
    /// `m_vectorAttributes`.
    VectorAttribute,
    /// `m_textureAttributes` (empty in every game file).
    TextureAttribute,
    /// `m_stringAttributes`.
    StringAttribute,
}

/// What an item of a list holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueType {
    Int,
    Float,
    Vector,
    Texture,
    Expression,
    String,
}

impl Kind {
    pub const ALL: [Kind; 11] = [
        Kind::Int,
        Kind::Float,
        Kind::Vector,
        Kind::Texture,
        Kind::Dynamic,
        Kind::DynamicTexture,
        Kind::IntAttribute,
        Kind::FloatAttribute,
        Kind::VectorAttribute,
        Kind::TextureAttribute,
        Kind::StringAttribute,
    ];

    /// The DATA member that holds the list.
    pub fn member(self) -> &'static str {
        match self {
            Kind::Int => "m_intParams",
            Kind::Float => "m_floatParams",
            Kind::Vector => "m_vectorParams",
            Kind::Texture => "m_textureParams",
            Kind::Dynamic => "m_dynamicParams",
            Kind::DynamicTexture => "m_dynamicTextureParams",
            Kind::IntAttribute => "m_intAttributes",
            Kind::FloatAttribute => "m_floatAttributes",
            Kind::VectorAttribute => "m_vectorAttributes",
            Kind::TextureAttribute => "m_textureAttributes",
            Kind::StringAttribute => "m_stringAttributes",
        }
    }

    /// The item member that holds the value, after `m_name`.
    pub fn value_key(self) -> &'static str {
        match self.value_type() {
            ValueType::Int => "m_nValue",
            ValueType::Float => "m_flValue",
            ValueType::Texture => "m_pValue",
            ValueType::Vector | ValueType::Expression | ValueType::String => "m_value",
        }
    }

    pub fn value_type(self) -> ValueType {
        match self {
            Kind::Int | Kind::IntAttribute => ValueType::Int,
            Kind::Float | Kind::FloatAttribute => ValueType::Float,
            Kind::Vector | Kind::VectorAttribute => ValueType::Vector,
            Kind::Texture | Kind::TextureAttribute => ValueType::Texture,
            Kind::Dynamic | Kind::DynamicTexture => ValueType::Expression,
            Kind::StringAttribute => ValueType::String,
        }
    }

    /// Params feed shader variables; attributes are read by tools, physics and the map builder.
    pub fn is_param(self) -> bool {
        matches!(self, Kind::Int | Kind::Float | Kind::Vector | Kind::Texture | Kind::Dynamic | Kind::DynamicTexture)
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.member())
    }
}

/// A value as a list item holds it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value<'a> {
    Int(i32),
    Float(f32),
    Vector([f32; 4]),
    /// A `.vtex` path without `_c`.
    Texture(&'a str),
    /// Compiled expression bytes, kept as stored.
    Expression(&'a [u8]),
    String(&'a str),
}

impl Value<'_> {
    pub fn value_type(&self) -> ValueType {
        match self {
            Value::Int(_) => ValueType::Int,
            Value::Float(_) => ValueType::Float,
            Value::Vector(_) => ValueType::Vector,
            Value::Texture(_) => ValueType::Texture,
            Value::Expression(_) => ValueType::Expression,
            Value::String(_) => ValueType::String,
        }
    }
}

/// One list item.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Param<'a> {
    pub name: &'a str,
    pub value: Value<'a>,
}

/// The compiler's order for list items: by name, ASCII case ignored.
pub fn name_order(a: &str, b: &str) -> Ordering {
    a.bytes().map(|c| c.to_ascii_lowercase()).cmp(b.bytes().map(|c| c.to_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_ignores_case_only() {
        assert_eq!(name_order("TextureColor", "g_flX"), Ordering::Greater);
        assert_eq!(name_order("g_vColorTint1", "g_VCOLORTINT1"), Ordering::Equal);
        assert_eq!(name_order("a_b", "aB"), Ordering::Less);
        assert_eq!(name_order("F_ALPHA_TEST", "F_ALPHA"), Ordering::Greater);
    }

    #[test]
    fn kinds_name_their_members() {
        assert_eq!(Kind::ALL.len(), 11);
        assert_eq!(Kind::Texture.value_key(), "m_pValue");
        assert_eq!(Kind::IntAttribute.value_key(), "m_nValue");
        assert_eq!(Kind::StringAttribute.value_key(), "m_value");
        assert!(Kind::Dynamic.is_param() && !Kind::StringAttribute.is_param());
    }
}
