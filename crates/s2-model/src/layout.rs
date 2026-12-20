//! Vertex layouts as typed descriptions: element semantics, formats and offsets, without reading the vertices.

use crate::ctrl::BufferDesc;

/// A DXGI format number as the layouts store it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Format(pub u32);

// (number, name, bytes) for every format a vertex element can use.
const FORMATS: &[(u32, &str, u32)] = &[
    (1, "R32G32B32A32_TYPELESS", 16),
    (2, "R32G32B32A32_FLOAT", 16),
    (3, "R32G32B32A32_UINT", 16),
    (4, "R32G32B32A32_SINT", 16),
    (5, "R32G32B32_TYPELESS", 12),
    (6, "R32G32B32_FLOAT", 12),
    (7, "R32G32B32_UINT", 12),
    (8, "R32G32B32_SINT", 12),
    (9, "R16G16B16A16_TYPELESS", 8),
    (10, "R16G16B16A16_FLOAT", 8),
    (11, "R16G16B16A16_UNORM", 8),
    (12, "R16G16B16A16_UINT", 8),
    (13, "R16G16B16A16_SNORM", 8),
    (14, "R16G16B16A16_SINT", 8),
    (15, "R32G32_TYPELESS", 8),
    (16, "R32G32_FLOAT", 8),
    (17, "R32G32_UINT", 8),
    (18, "R32G32_SINT", 8),
    (23, "R10G10B10A2_TYPELESS", 4),
    (24, "R10G10B10A2_UNORM", 4),
    (25, "R10G10B10A2_UINT", 4),
    (26, "R11G11B10_FLOAT", 4),
    (27, "R8G8B8A8_TYPELESS", 4),
    (28, "R8G8B8A8_UNORM", 4),
    (29, "R8G8B8A8_UNORM_SRGB", 4),
    (30, "R8G8B8A8_UINT", 4),
    (31, "R8G8B8A8_SNORM", 4),
    (32, "R8G8B8A8_SINT", 4),
    (33, "R16G16_TYPELESS", 4),
    (34, "R16G16_FLOAT", 4),
    (35, "R16G16_UNORM", 4),
    (36, "R16G16_UINT", 4),
    (37, "R16G16_SNORM", 4),
    (38, "R16G16_SINT", 4),
    (39, "R32_TYPELESS", 4),
    (41, "R32_FLOAT", 4),
    (42, "R32_UINT", 4),
    (43, "R32_SINT", 4),
    (48, "R8G8_TYPELESS", 2),
    (49, "R8G8_UNORM", 2),
    (50, "R8G8_UINT", 2),
    (51, "R8G8_SNORM", 2),
    (52, "R8G8_SINT", 2),
    (53, "R16_TYPELESS", 2),
    (54, "R16_FLOAT", 2),
    (56, "R16_UNORM", 2),
    (57, "R16_UINT", 2),
    (58, "R16_SNORM", 2),
    (59, "R16_SINT", 2),
    (60, "R8_TYPELESS", 1),
    (61, "R8_UNORM", 1),
    (62, "R8_UINT", 1),
    (63, "R8_SNORM", 1),
    (64, "R8_SINT", 1),
    (87, "B8G8R8A8_UNORM", 4),
];

impl Format {
    fn entry(self) -> Option<&'static (u32, &'static str, u32)> {
        FORMATS.iter().find(|f| f.0 == self.0)
    }

    /// The DXGI name without its prefix, for a vertex format.
    pub fn name(self) -> Option<&'static str> {
        self.entry().map(|f| f.1)
    }

    /// Bytes one element of this format takes.
    pub fn size(self) -> Option<u32> {
        self.entry().map(|f| f.2)
    }
}

/// One element of a vertex layout.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VertexElement {
    /// `POSITION`, `TEXCOORD`, `NORMAL`, `BLENDINDICES`, ... (the engine compares them without regard to case).
    pub semantic: String,
    pub semantic_index: u32,
    pub format: Format,
    /// Byte offset in the vertex.
    pub offset: u32,
    pub slot: u32,
    pub per_instance: bool,
    /// The shader's name for it (`PosXyz`, `CompressedTangentFrame`, ...); the old layout has none.
    pub shader_semantic: Option<String>,
}

/// A vertex buffer's layout.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VertexLayout {
    pub stride: u32,
    pub elements: Vec<VertexElement>,
}

impl VertexLayout {
    /// Whether every element has a known format and lies inside the stride.
    pub fn fits(&self) -> bool {
        self.elements.iter().all(|e| e.format.size().is_some_and(|s| u64::from(e.offset) + u64::from(s) <= u64::from(self.stride)))
    }
}

impl BufferDesc {
    /// The typed layout; `None` for a buffer without layout fields (index buffers).
    pub fn vertex_layout(&self) -> Option<VertexLayout> {
        if self.layout.is_empty() {
            return None;
        }
        let u = |v: i64| u32::try_from(v).unwrap_or(u32::MAX);
        let elements = self
            .layout
            .iter()
            .map(|f| VertexElement {
                semantic: f.semantic.clone(),
                semantic_index: u(f.semantic_index),
                format: Format(u(f.format)),
                offset: u(f.offset),
                slot: u(f.slot),
                per_instance: f.slot_type == "RENDER_SLOT_PER_INSTANCE",
                shader_semantic: Some(f.shader_semantic.clone()),
            })
            .collect();
        Some(VertexLayout { stride: self.element_size, elements })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_have_names_and_sizes() {
        assert_eq!((Format(6).name(), Format(6).size()), (Some("R32G32B32_FLOAT"), Some(12)));
        assert_eq!(Format(42).size(), Some(4));
        assert_eq!(Format(12).size(), Some(8));
        assert_eq!(Format(999).size(), None);
        let l = VertexLayout {
            stride: 16,
            elements: vec![VertexElement {
                semantic: "POSITION".into(),
                semantic_index: 0,
                format: Format(6),
                offset: 4,
                slot: 0,
                per_instance: false,
                shader_semantic: None,
            }],
        };
        assert!(l.fits());
        let over = VertexLayout { stride: 15, ..l };
        assert!(!over.fits());
    }
}
