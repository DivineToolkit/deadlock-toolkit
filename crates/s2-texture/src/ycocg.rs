use s2_kv3::Value;
use s2_resource::{FourCC, Resource};

const MARK: &str = "YCoCg Conversion";

/// The texture compiler names a YCoCg conversion among the special dependencies of the edit info.
pub(crate) fn detect(r: &Resource<'_>) -> bool {
    names(r, MARK)
}

/// Whether a special dependency of the edit info names `phrase` (such as the mip filter, "Mip None").
pub(crate) fn names(r: &Resource<'_>, phrase: &str) -> bool {
    for kind in [FourCC::RED2, FourCC::REDI] {
        let Some((_, block)) = r.find(kind) else { continue };
        match s2_kv3::decode(block) {
            Ok(doc) if named(&doc.to_value(), phrase) => return true,
            Ok(_) => {}
            // Old REDI blocks are not KV3; the name is plain text there.
            Err(_) if block.windows(phrase.len()).any(|w| w == phrase.as_bytes()) => return true,
            Err(_) => {}
        }
    }
    false
}

fn named(v: &Value, phrase: &str) -> bool {
    let deps = v.get("m_SpecialDependencies").and_then(Value::as_array).unwrap_or_default();
    deps.iter().any(|d| d.get("m_String").and_then(Value::as_str).is_some_and(|s| s.contains(phrase)))
}

#[cfg(test)]
mod tests {
    use s2_kv3::{Compression, Document, Guid, Header, Node, Val, Version, WireType};

    use super::*;
    use crate::testutil::{file_with, Tex};
    use crate::Texture;

    fn text(s: &str) -> Node {
        Node::new(WireType::String, Val::String(s.into()))
    }

    // A KV3 block with `m_SpecialDependencies` naming `dep` and `m_Other` holding `other`.
    fn edit_info(dep: &str, other: &str) -> Vec<u8> {
        let entry = Node::new(WireType::Object, Val::Object(vec![("m_String".into(), text(dep))]));
        let root = Node::new(
            WireType::Object,
            Val::Object(vec![("m_SpecialDependencies".into(), Node::new(WireType::Array, Val::Array(vec![entry]))), ("m_Other".into(), text(other))]),
        );
        let header = Header { version: Version::V4, format: Guid::GENERIC, compression: Compression::None, dict_id: 0 };
        Document::new(header, root).encode().unwrap()
    }

    fn ycocg(blocks: &[(FourCC, Vec<u8>)]) -> bool {
        let f = file_with(blocks, &Tex::new(2, 4, 4, 1).data(), &[0; 16]);
        Texture::parse(&f).unwrap().is_ycocg()
    }

    #[test]
    fn only_the_special_dependencies_of_a_decoded_block_count() {
        assert!(ycocg(&[(FourCC::RED2, edit_info("Image YCoCg Conversion", ""))]));
        // The phrase elsewhere in a block that decodes does not count, in either block kind.
        assert!(!ycocg(&[(FourCC::RED2, edit_info("Image", "YCoCg Conversion"))]));
        assert!(!ycocg(&[(FourCC::REDI, edit_info("Image", "YCoCg Conversion"))]));
        // A block that is not KV3 is searched as text; a later block is still read.
        assert!(ycocg(&[(FourCC::RED2, edit_info("Image", "")), (FourCC::REDI, b"plain YCoCg Conversion text".to_vec())]));
    }
}
