//! The texture compiler's mip filters, as the edit info names them (`Texture Compiler Version Mip <name>`).

#[cfg(any(test, feature = "encode"))]
use s2_kv3::{Node, Val, WireType};
#[cfg(feature = "encode")]
use s2_resource::{FourCC, Resource};

use crate::Texture;

#[cfg(feature = "encode")]
const PREFIX: &str = "Texture Compiler Version Mip ";

/// How the compiler filters a texture's colour mips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum ColorMips {
    /// Each mip the 2x2 mean of the one above (`Mip Box`).
    #[default]
    Box,
    /// Each mip the 2x2 mean weighted by alpha, and texels with no alpha coloured from texels with alpha
    /// within 2 (`Mip AlphaWeighted`). Power-of-two sizes only.
    AlphaWeighted,
}

/// How the compiler filters a texture's alpha mips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum AlphaMips {
    /// Each mip the 2x2 mean of the one above (`Mip Box`).
    #[default]
    Box,
    /// The box mip scaled so the share of texels an alpha test at 0.5 keeps stays that of mip 0
    /// (`Mip PreserveCoverage`). Power-of-two sizes only.
    PreserveCoverage,
}

/// The mip filters of a texture's colour and alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub struct MipFilters {
    pub color: ColorMips,
    pub alpha: AlphaMips,
}

impl MipFilters {
    /// Box for both, the compiler's default.
    pub const BOX: MipFilters = MipFilters::new(ColorMips::Box, AlphaMips::Box);
    /// What the game's alpha-tested colour textures name: alpha-weighted colour, coverage-preserving alpha.
    pub const ALPHA_TEST: MipFilters = MipFilters::new(ColorMips::AlphaWeighted, AlphaMips::PreserveCoverage);
    /// What the game's translucent colour textures name: alpha-weighted colour, box alpha.
    pub const TRANSLUCENT: MipFilters = MipFilters::new(ColorMips::AlphaWeighted, AlphaMips::Box);

    pub const fn new(color: ColorMips, alpha: AlphaMips) -> MipFilters {
        MipFilters { color, alpha }
    }

    /// Whether every filter is box.
    pub fn is_box(self) -> bool {
        self == MipFilters::BOX
    }

    /// The names the edit info lists, with the fingerprint the compiler gives each.
    #[cfg(feature = "encode")]
    fn names(self) -> Vec<(&'static str, u64)> {
        let mut out = Vec::new();
        if self.color == ColorMips::AlphaWeighted {
            out.push(("AlphaWeighted", 1));
        }
        if self.color == ColorMips::Box || self.alpha == AlphaMips::Box {
            out.push(("Box", 1));
        }
        if self.alpha == AlphaMips::PreserveCoverage {
            out.push(("PreserveCoverage", 5));
        }
        out
    }
}

impl Texture<'_> {
    /// The mip filters the edit info names: alpha-weighted colour when it names `Mip AlphaWeighted`,
    /// coverage-preserving alpha when it names `Mip PreserveCoverage`, box otherwise.
    pub fn mip_filters(&self) -> MipFilters {
        let r = self.resource();
        let color = if crate::ycocg::names(r, "Mip AlphaWeighted") { ColorMips::AlphaWeighted } else { ColorMips::Box };
        let alpha = if crate::ycocg::names(r, "Mip PreserveCoverage") { AlphaMips::PreserveCoverage } else { AlphaMips::Box };
        MipFilters::new(color, alpha)
    }
}

/// The RED2 block with its mip filter entries replaced by those of `filters`, kept in the compiler's sorted order;
/// `None` when there is no RED2 block that decodes with a list of special dependencies.
#[cfg(feature = "encode")]
pub(crate) fn renamed(r: &Resource<'_>, filters: MipFilters) -> Option<Vec<u8>> {
    let (_, block) = r.find(FourCC::RED2)?;
    let mut doc = s2_kv3::decode(block).ok()?;
    let Val::Object(members) = &mut doc.root.value else { return None };
    let (_, deps) = members.iter_mut().find(|(k, _)| k == "m_SpecialDependencies")?;
    // The game's files hold a typed array of objects; a plain array of object nodes reads the same.
    match &mut deps.value {
        Val::Typed(t) if t.elem == WireType::Object => rename(&mut t.items, filters),
        Val::Array(list) => {
            let mut items: Vec<Val> = list.drain(..).map(|n| n.value).collect();
            rename(&mut items, filters);
            list.extend(items.into_iter().map(|v| Node::new(WireType::Object, v)));
        }
        _ => return None,
    }
    doc.encode().ok()
}

#[cfg(feature = "encode")]
fn rename(items: &mut Vec<Val>, filters: MipFilters) {
    let name = |v: &Val| match v {
        Val::Object(m) => m.iter().find(|(k, _)| k == "m_String").and_then(|(_, n)| n.to_value().as_str().map(str::to_owned)).unwrap_or_default(),
        _ => String::new(),
    };
    items.retain(|v| !name(v).strip_prefix(PREFIX).is_some_and(|m| ["Box", "AlphaWeighted", "PreserveCoverage"].contains(&m)));
    for (mip, fingerprint) in filters.names() {
        let full = format!("{PREFIX}{mip}");
        let at = items.iter().position(|v| name(v) > full).unwrap_or(items.len());
        items.insert(at, entry(&full, fingerprint, 0));
    }
}

/// One special dependency as the compiler writes it.
#[cfg(any(test, feature = "encode"))]
pub(crate) fn entry(name: &str, fingerprint: u64, user: u64) -> Val {
    let text = |s: &str| Node::new(WireType::String, Val::String(s.into()));
    Val::Object(vec![
        ("m_String".into(), text(name)),
        ("m_CompilerIdentifier".into(), text("CompileTexture")),
        ("m_nFingerprint".into(), number(fingerprint)),
        ("m_nUserData".into(), number(user)),
    ])
}

/// A number node as the game's edit info stores one: 0 and 1 in their own types, others as 32-bit unsigned.
#[cfg(any(test, feature = "encode"))]
pub(crate) fn number(v: u64) -> Node {
    match (v, u32::try_from(v)) {
        (0, _) => Node::new(WireType::Int64Zero, Val::None),
        (1, _) => Node::new(WireType::Int64One, Val::None),
        (_, Ok(_)) => Node::new(WireType::UInt32, Val::UInt(v)),
        _ => Node::new(WireType::UInt64, Val::UInt(v)),
    }
}

/// The special dependencies as the game's edit info holds them: a typed array of objects.
#[cfg(any(test, feature = "encode"))]
pub(crate) fn specials(deps: &[(&str, u64, u64)]) -> Node {
    let items = deps.iter().map(|(s, f, u)| entry(s, *f, *u)).collect();
    Node::new(WireType::ArrayTypedByteLength, Val::Typed(s2_kv3::Typed { elem: WireType::Object, flag: None, items }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{named_file, Tex};

    fn named(mips: &[&str]) -> Vec<u8> {
        named_file(&Tex::new(4, 4, 4, 1), mips, &[0; 64])
    }

    #[cfg(feature = "encode")]
    fn strings(file: &[u8]) -> Vec<(String, Option<i64>)> {
        let t = Texture::parse(file).unwrap();
        let doc = s2_kv3::decode(t.resource().find(FourCC::RED2).unwrap().1).unwrap().to_value();
        let list = doc.get("m_SpecialDependencies").and_then(s2_kv3::Value::as_array).unwrap();
        list.iter()
            .map(|d| (d.get("m_String").and_then(s2_kv3::Value::as_str).unwrap().to_owned(), d.get("m_nFingerprint").and_then(s2_kv3::Value::as_i64)))
            .collect()
    }

    #[test]
    fn the_filters_are_read_from_the_edit_info() {
        let filters = |mips: &[&str]| Texture::parse(&named(mips)).unwrap().mip_filters();
        assert_eq!(filters(&["Box"]), MipFilters::BOX);
        assert_eq!(filters(&["AlphaWeighted", "Box"]), MipFilters::TRANSLUCENT);
        assert_eq!(filters(&["AlphaWeighted", "PreserveCoverage"]), MipFilters::ALPHA_TEST);
        assert_eq!(filters(&[]), MipFilters::BOX);
    }

    #[cfg(feature = "encode")]
    #[test]
    fn renaming_lists_the_filters_in_sorted_order_with_the_compilers_fingerprints() {
        let f = named(&["Box"]);
        let t = Texture::parse(&f).unwrap();
        let red = renamed(t.resource(), MipFilters::ALPHA_TEST).unwrap();
        let out = t.rebuild_red(Some(red), t.data().to_vec(), t.pixels().to_vec()).unwrap();
        let want = [
            ("Texture Compiler Version".to_string(), Some(11)),
            (format!("{PREFIX}AlphaWeighted"), Some(1)),
            (format!("{PREFIX}PreserveCoverage"), Some(5)),
            ("Texture Encode Quality".to_string(), Some(1)),
        ];
        assert_eq!(strings(&out), want);
        let back = Texture::parse(&out).unwrap();
        assert_eq!(back.mip_filters(), MipFilters::ALPHA_TEST);
        // And back to box: one entry again; the same filters give the same block.
        let red = renamed(back.resource(), MipFilters::BOX).unwrap();
        assert_eq!(strings(&back.rebuild_red(Some(red), back.data().to_vec(), back.pixels().to_vec()).unwrap()), strings(&f));
        assert_eq!(renamed(t.resource(), MipFilters::BOX).as_deref(), Some(t.resource().find(FourCC::RED2).unwrap().1));
    }

    #[cfg(feature = "encode")]
    #[test]
    fn a_plain_array_of_entries_is_renamed_too() {
        use s2_kv3::{Compression, Document, Guid, Header, Version};
        let list = [("Texture Compiler Version", 11, 0), ("Texture Compiler Version Mip Box", 1, 0)]
            .iter()
            .map(|(s, f, u)| Node::new(WireType::Object, entry(s, *f, *u)))
            .collect();
        let root = Node::new(WireType::Object, Val::Object(vec![("m_SpecialDependencies".into(), Node::new(WireType::Array, Val::Array(list)))]));
        let header = Header { version: Version::V4, format: Guid::GENERIC, compression: Compression::None, dict_id: 0 };
        let red = Document::new(header, root).encode().unwrap();
        let f = crate::testutil::file_with(&[(FourCC::RED2, red)], &Tex::new(4, 4, 4, 1).data(), &[0; 64]);
        let t = Texture::parse(&f).unwrap();
        let out = t.rebuild_red(renamed(t.resource(), MipFilters::TRANSLUCENT), t.data().to_vec(), t.pixels().to_vec()).unwrap();
        assert_eq!(Texture::parse(&out).unwrap().mip_filters(), MipFilters::TRANSLUCENT);
    }

    #[cfg(feature = "encode")]
    #[test]
    fn a_texture_without_a_readable_edit_info_is_not_renamed() {
        let t = Tex::new(4, 4, 4, 1);
        let f = t.file(&[0; 64]);
        assert!(renamed(Texture::parse(&f).unwrap().resource(), MipFilters::ALPHA_TEST).is_none());
    }
}
