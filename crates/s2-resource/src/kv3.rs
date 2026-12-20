//! The DATA block of a compiled file read as KeyValues3 (feature `kv3`).

use crate::{Resource, ResourceError};

/// Why the DATA block did not read as a document; the text is the container's or the block's own.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DataError {
    /// The container did not parse, or has no DATA block.
    #[error(transparent)]
    Resource(#[from] ResourceError),
    /// The DATA block is not a readable KV3 document.
    #[error(transparent)]
    Kv3(#[from] s2_kv3::Error),
}

/// The KV3 document in the DATA block of `file`.
pub fn data_document(file: &[u8], options: s2_kv3::DecodeOptions) -> Result<s2_kv3::Document, DataError> {
    let res = Resource::parse(file)?;
    Ok(s2_kv3::decode_with(res.data()?, options)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FourCC, ResourceBuf};
    use s2_kv3::{Compression, DecodeOptions, Document, Guid, Header, Node, Typed, Val, Value, Version, WireType};

    fn block(items: usize) -> Vec<u8> {
        let header = Header { version: Version::V5, format: Guid::GENERIC, compression: Compression::None, dict_id: 0 };
        let list = Node::new(WireType::ArrayTypedAux, Val::Typed(Typed { elem: WireType::True, flag: None, items: vec![Val::None; items] }));
        let root = Node::new(WireType::Object, Val::Object(vec![("a".into(), list), ("b".into(), Node::new(WireType::Int32, Val::Int(7)))]));
        Document::new(header, root).encode().unwrap()
    }

    fn file(data: Option<Vec<u8>>) -> Vec<u8> {
        let mut buf = ResourceBuf::new(1);
        buf.push(FourCC::RED2, b"red2".to_vec()).unwrap();
        if let Some(d) = data {
            buf.push(FourCC::DATA, d).unwrap();
        }
        buf.encode()
    }

    // The block with one item, its count zeroed: the only byte that differs from two items.
    fn empty_block() -> Vec<u8> {
        let (one, two) = (block(1), block(2));
        let at = (0..one.len()).find(|&i| one[i] != two[i]).unwrap();
        let mut empty = one;
        empty[at] = 0;
        empty
    }

    #[test]
    fn reads_the_data_block_as_a_document() {
        let doc = data_document(&file(Some(block(1))), DecodeOptions::default()).unwrap();
        assert_eq!(doc.to_value().get("b"), Some(&Value::Int(7)));
        assert_eq!(doc, s2_kv3::decode(&block(1)).unwrap());
    }

    #[test]
    fn errors_keep_the_text_of_their_source() {
        let no_data = data_document(&file(None), DecodeOptions::default()).unwrap_err();
        assert!(matches!(no_data, DataError::Resource(ResourceError::MissingBlock(FourCC::DATA))));
        assert_eq!(no_data.to_string(), ResourceError::MissingBlock(FourCC::DATA).to_string());
        let short = data_document(&[1, 2, 3], DecodeOptions::default()).unwrap_err();
        assert_eq!(short.to_string(), Resource::parse(&[1, 2, 3]).unwrap_err().to_string());
        let junk = data_document(&file(Some(vec![0; 8])), DecodeOptions::default()).unwrap_err();
        assert_eq!(junk.to_string(), s2_kv3::decode(&[0; 8]).unwrap_err().to_string());
    }

    #[test]
    fn options_reach_the_decoder() {
        let f = file(Some(empty_block()));
        assert!(matches!(data_document(&f, DecodeOptions::default()), Err(DataError::Kv3(s2_kv3::Error::EmptyTypedArray))));
        assert!(data_document(&f, DecodeOptions::lenient(None)).unwrap().has_empty_typed());
        let big = file(Some(block(1)));
        assert!(matches!(
            data_document(&big, DecodeOptions { max_heap_bytes: Some(16), ..Default::default() }),
            Err(DataError::Kv3(s2_kv3::Error::TooLarge { .. }))
        ));
    }
}
