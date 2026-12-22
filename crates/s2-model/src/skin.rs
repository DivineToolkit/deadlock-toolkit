//! Vertex positions and skinning decoded from a vertex buffer.
//!
//! Blend elements are packed as `scenesystem.dll` packs them (`sub_1804D6100`): the index format follows the
//! weights per vertex and the largest index, the weight format follows the weights per vertex. 16-bit weights
//! (format 11 with 4 indices, 3 with 8) and R16G16_SINT indices (38) come from the packer only: no game file uses them.

use crate::error::{Error, Result};
use crate::layout::{VertexElement, VertexLayout};
use crate::model::{BufferAt, BufferList, Model};

/// Positions and skinning of one vertex buffer.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct Vertices {
    /// `POSITION`, one per vertex.
    pub positions: Vec<[f32; 3]>,
    /// Influences per vertex: 0 without `BLENDINDICES`, 1 without weights, else the slots of the packed elements.
    pub influences: usize,
    /// Mesh-local bone indices as stored, `influences` per vertex: indices into the mesh's own skeleton.
    pub joints: Vec<u16>,
    /// Weights in 0..=1, `influences` per vertex; a vertex's weights sum to 1 within the stored precision.
    pub weights: Vec<f32>,
    /// The model skeleton bone of each mesh-local index: the mesh's run of `m_remappingTable`, taken by the mesh's
    /// place in `CTRL` (equal to `m_nMeshIndex` in all 8,417 game meshes); `None` where the run holds -1 or a bone past the skeleton.
    pub bones: Vec<Option<usize>>,
}

impl Vertices {
    /// Number of vertices.
    pub fn len(&self) -> usize {
        self.positions.len()
    }

    /// Whether the buffer has no vertices.
    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    /// The model skeleton bone a mesh-local index stands for.
    pub fn bone(&self, joint: u16) -> Option<usize> {
        self.bones.get(usize::from(joint)).copied().flatten()
    }

    /// Influence `slot` of `vertex`: its model skeleton bone (if the remapping table has one) and weight.
    pub fn influence(&self, vertex: usize, slot: usize) -> Option<(Option<usize>, f32)> {
        if slot >= self.influences {
            return None;
        }
        let i = vertex.checked_mul(self.influences)?.checked_add(slot)?;
        Some((self.bone(*self.joints.get(i)?), *self.weights.get(i)?))
    }
}

/// How a blend index element stores its slots.
#[derive(Clone, Copy)]
struct Indices {
    slots: usize,
    wide: bool,
    // Weights per vertex the packer chose this format for: up to 4 or up to 8.
    group: usize,
}

fn indices(format: u32) -> Option<Indices> {
    Some(match format {
        30 => Indices { slots: 4, wide: false, group: 4 },
        12 => Indices { slots: 8, wide: false, group: 8 },
        38 => Indices { slots: 2, wide: true, group: 4 },
        14 => Indices { slots: 4, wide: true, group: 4 },
        4 => Indices { slots: 8, wide: true, group: 8 },
        _ => return None,
    })
}

// Whether the weight element holds one byte or two per weight, for the index element's group.
fn wide_weights(format: u32, group: usize) -> Option<bool> {
    match (format, group) {
        (28, 4) | (11, 8) => Some(false),
        (11, 4) | (3, 8) => Some(true),
        _ => None,
    }
}

fn element<'l>(l: &'l VertexLayout, names: &[&str]) -> Option<&'l VertexElement> {
    l.elements.iter().find(|e| e.semantic_index == 0 && names.iter().any(|n| e.semantic.eq_ignore_ascii_case(n)))
}

fn bytes<const N: usize>(v: &[u8], at: usize) -> Option<[u8; N]> {
    v.get(at..at.checked_add(N)?)?.try_into().ok()
}

impl Model<'_> {
    /// Decodes `POSITION`, `BLENDINDICES` and `BLENDWEIGHT` of a vertex buffer. Joints stay mesh-local;
    /// [`Vertices::bones`] maps them through the mesh's run of `m_remappingTable` (by `CTRL` order, which is
    /// `m_nMeshIndex` in every game file).
    pub fn vertices(&self, at: BufferAt) -> Result<Vertices> {
        let bad = |semantic: &'static str, reason: &'static str| Error::Vertex { at, semantic, reason };
        let mesh = match at {
            BufferAt::List { mesh, list: BufferList::Vertex, .. } | BufferAt::Vbib { mesh, index: false, .. } => mesh,
            _ => return Err(bad("POSITION", "is in no render vertex buffer")),
        };
        let info = self.mesh_infos(mesh)?.into_iter().find(|b| b.at == at).ok_or(Error::NoBuffer(at))?;
        let layout = info.layout.as_ref().ok_or(bad("POSITION", "missing: the buffer has no layout"))?;
        if !layout.fits() {
            return Err(bad("POSITION", "an element lies outside the vertex"));
        }
        let pos = element(layout, &["POSITION"]).ok_or(bad("POSITION", "missing"))?;
        if pos.format.0 != 6 {
            return Err(bad("POSITION", "in a format other than R32G32B32_FLOAT"));
        }
        let blend = element(layout, &["BLENDINDICES"]);
        let weight = element(layout, &["BLENDWEIGHT", "BLENDWEIGHTS"]);
        let packed = match blend {
            Some(e) => Some(indices(e.format.0).ok_or(bad("BLENDINDICES", "in a format the packer does not write"))?),
            None if weight.is_some() => return Err(bad("BLENDWEIGHT", "without BLENDINDICES")),
            None => None,
        };
        let wide = match (packed, weight) {
            (Some(p), Some(w)) => Some(wide_weights(w.format.0, p.group).ok_or(bad("BLENDWEIGHT", "in a format that does not go with the indices"))?),
            _ => None,
        };
        let influences = match (packed, wide) {
            (None, _) => 0,
            (Some(_), None) => 1,
            (Some(p), Some(_)) => p.slots,
        };
        // The output counts against the buffer limit too: 12 bytes a position, 2 + 4 a slot.
        let slots = u64::from(info.count).saturating_mul(influences as u64);
        let need = u64::from(info.count).saturating_mul(12).saturating_add(slots.saturating_mul(6));
        let limit = self.limits.buffer_limit();
        if need > limit {
            return Err(Error::TooLarge { need, limit });
        }
        let raw = self.decode_buffer(at)?;
        let stride = info.stride as usize;
        let count = raw.len().checked_div(stride).unwrap_or(0);
        let mut out = Vertices { influences, ..Vertices::default() };
        out.positions.try_reserve_exact(count).map_err(|_| Error::TooLarge { need: count as u64, limit: self.limits.buffer_limit() })?;
        let slots = count.saturating_mul(influences);
        out.joints.try_reserve_exact(slots).map_err(|_| Error::TooLarge { need: slots as u64, limit: self.limits.buffer_limit() })?;
        out.weights.try_reserve_exact(slots).map_err(|_| Error::TooLarge { need: slots as u64, limit: self.limits.buffer_limit() })?;
        let short = || bad("POSITION", "an element lies outside the vertex");
        for v in raw.chunks_exact(stride.max(1)).take(count) {
            let o = pos.offset as usize;
            let f = |k: usize| bytes::<4>(v, o + 4 * k).map(f32::from_le_bytes).ok_or_else(short);
            out.positions.push([f(0)?, f(1)?, f(2)?]);
            let (Some(p), Some(e)) = (packed, blend) else { continue };
            let o = e.offset as usize;
            let joint = |k: usize| if p.wide { bytes::<2>(v, o + 2 * k).map(u16::from_le_bytes) } else { v.get(o + k).map(|&b| u16::from(b)) };
            match (weight, wide) {
                (Some(w), Some(wide)) => {
                    let wo = w.offset as usize;
                    for k in 0..p.slots {
                        out.joints.push(joint(k).ok_or_else(short)?);
                        let x = if wide {
                            bytes::<2>(v, wo + 2 * k).map(|b| f32::from(u16::from_le_bytes(b)) / 65535.0)
                        } else {
                            v.get(wo + k).map(|&b| f32::from(b) / 255.0)
                        };
                        out.weights.push(x.ok_or_else(short)?);
                    }
                }
                _ => {
                    // Without weights the vertex follows its first index alone.
                    out.joints.push(joint(0).ok_or_else(short)?);
                    out.weights.push(1.0);
                }
            }
        }
        out.bones = self.mesh_remap(mesh)?;
        Ok(out)
    }

    // The mesh's run of the remapping table, each entry checked against the skeleton.
    fn mesh_remap(&self, mesh: usize) -> Result<Vec<Option<usize>>> {
        let (table, starts) = self.remapping()?;
        let bones = self.skeleton()?.len();
        let Some(start) = starts.get(mesh).and_then(|&s| usize::try_from(s).ok()) else { return Ok(Vec::new()) };
        let end = starts.get(mesh + 1).and_then(|&s| usize::try_from(s).ok()).unwrap_or(table.len()).min(table.len());
        Ok(table.get(start..end).unwrap_or_default().iter().map(|&b| usize::try_from(b).ok().filter(|&b| b < bones)).collect())
    }
}

#[cfg(test)]
mod tests {
    use s2_kv3::{Value, Version};
    use s2_resource::FourCC;

    use super::*;
    use crate::testutil::{ctrl, data, file, mdat, refs, MAT};

    fn obj(m: Vec<(&str, Value)>) -> Value {
        Value::Object(m.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }

    fn field(name: &str, format: u64, offset: i64) -> Value {
        obj(vec![
            ("m_pSemanticName", Value::String(name.into())),
            ("m_nSemanticIndex", Value::Int(0)),
            ("m_Format", Value::UInt(format)),
            ("m_nOffset", Value::Int(offset)),
            ("m_nSlot", Value::Int(0)),
            ("m_nSlotType", Value::String("RENDER_SLOT_PER_VERTEX".into())),
            ("m_szShaderSemantic", Value::String(String::new())),
        ])
    }

    // One mesh whose two vertices are `vertices` (raw), laid out by `fields` at `stride`.
    fn skinned(stride: u64, fields: Vec<Value>, vertices: Vec<u8>) -> Vec<u8> {
        let v = Version::V5;
        let buf = |block: i64, count: u64, size: u64, layout: Vec<Value>| {
            obj(vec![
                ("m_nBlockIndex", Value::Int(block)),
                ("m_nElementCount", Value::UInt(count)),
                ("m_nElementSizeInBytes", Value::UInt(size)),
                ("m_bMeshoptCompressed", Value::Bool(false)),
                ("m_bMeshoptIndexSequence", Value::Bool(false)),
                ("m_bCompressedZSTD", Value::Bool(false)),
                ("m_inputLayoutFields", Value::Array(layout)),
            ])
        };
        let entry = obj(vec![
            ("m_Name", Value::String("mesh0".into())),
            ("m_nMeshIndex", Value::Int(0)),
            ("m_nDataBlock", Value::Int(2)),
            ("m_nMorphBlock", Value::Int(-1)),
            ("m_vertexBuffers", Value::Array(vec![buf(0, 2, stride, fields)])),
            ("m_indexBuffers", Value::Array(vec![buf(1, 3, 2, vec![])])),
            ("m_toolsBuffers", Value::Array(vec![])),
        ]);
        file(vec![
            (FourCC::MVTX, vertices),
            (FourCC::MIDX, vec![0, 0, 1, 0, 1, 0]),
            (FourCC::MDAT, mdat(v, MAT, &[])),
            (FourCC::CTRL, ctrl(v, vec![entry], vec![])),
            (FourCC::RERL, refs()),
            (FourCC::DATA, data(v, 1)),
        ])
    }

    fn vertex(p: [f32; 3], rest: &[u8]) -> Vec<u8> {
        let mut out: Vec<u8> = p.iter().flat_map(|x| x.to_le_bytes()).collect();
        out.extend_from_slice(rest);
        out
    }

    fn at() -> BufferAt {
        BufferAt::List { mesh: 0, list: BufferList::Vertex, buffer: 0 }
    }

    #[test]
    fn four_byte_indices_and_weights() {
        let fields = vec![field("POSITION", 6, 0), field("BLENDINDICES", 30, 12), field("blendweight", 28, 16)];
        let raw = [vertex([1.0, 2.0, 3.0], &[1, 0, 0, 0, 255, 0, 0, 0]), vertex([4.0, 5.0, 6.0], &[0, 1, 0, 0, 51, 204, 0, 0])].concat();
        let f = skinned(20, fields, raw);
        let m = Model::parse(&f).unwrap();
        let v = m.vertices(at()).unwrap();
        assert_eq!(v.positions, [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]]);
        assert_eq!(v.influences, 4);
        assert_eq!(v.joints, [1, 0, 0, 0, 0, 1, 0, 0]);
        assert_eq!(v.weights[4..6], [0.2, 0.8]);
        // The fixture's remapping run is bones 0 and 1.
        assert_eq!(v.bones, [Some(0), Some(1)]);
        assert_eq!(v.influence(1, 1), Some((Some(1), 0.8)));
        assert_eq!(v.influence(1, 4), None);
    }

    #[test]
    fn eight_weights_pack_bytes_into_sixteen_bit_formats() {
        let fields = vec![field("POSITION", 6, 0), field("BLENDINDICES", 12, 12), field("BLENDWEIGHT", 11, 20)];
        let raw =
            [vertex([0.0; 3], &[0, 1, 0, 0, 0, 0, 0, 0, 128, 127, 0, 0, 0, 0, 0, 0]), vertex([0.0; 3], &[1, 0, 0, 0, 0, 0, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0])]
                .concat();
        let m_bytes = skinned(28, fields, raw);
        let v = Model::parse(&m_bytes).unwrap().vertices(at()).unwrap();
        assert_eq!(v.influences, 8);
        assert_eq!(v.joints[..2], [0, 1]);
        assert_eq!(v.weights[..2], [128.0 / 255.0, 127.0 / 255.0]);
        assert_eq!(v.joints[8], 1);
    }

    #[test]
    fn wide_indices_and_rigid_vertices() {
        let fields = vec![field("POSITION", 6, 0), field("BLENDINDICES", 14, 12), field("BLENDWEIGHT", 28, 20)];
        let raw = [vertex([0.0; 3], &[1, 1, 0, 0, 0, 0, 0, 0, 255, 0, 0, 0]), vertex([0.0; 3], &[0; 12])].concat();
        let v = Model::parse(&skinned(24, fields, raw)).unwrap().vertices(at()).unwrap();
        assert_eq!((v.influences, v.joints[0], v.bone(257)), (4, 257, None));
        let fields = vec![field("POSITION", 6, 0), field("BLENDINDICES", 30, 12)];
        let raw = [vertex([0.0; 3], &[1, 1, 1, 1]), vertex([0.0; 3], &[0; 4])].concat();
        let v = Model::parse(&skinned(16, fields, raw)).unwrap().vertices(at()).unwrap();
        assert_eq!((v.influences, v.joints.as_slice(), v.weights.as_slice()), (1, &[1, 0][..], &[1.0, 1.0][..]));
    }

    #[test]
    fn formats_the_packer_does_not_write_are_refused() {
        let raw = [vertex([0.0; 3], &[0; 8]), vertex([0.0; 3], &[0; 8])].concat();
        let fields = vec![field("POSITION", 6, 0), field("BLENDINDICES", 30, 12), field("BLENDWEIGHT", 11, 16)];
        let raw24 = [vertex([0.0; 3], &[0; 12]), vertex([0.0; 3], &[0; 12])].concat();
        assert!(matches!(Model::parse(&skinned(24, fields, raw24)).unwrap().vertices(at()), Ok(v) if v.influences == 4));
        let fields = vec![field("POSITION", 6, 0), field("BLENDINDICES", 12, 12), field("BLENDWEIGHT", 28, 16)];
        assert!(matches!(Model::parse(&skinned(20, fields, raw.clone())).unwrap().vertices(at()), Err(Error::Vertex { semantic: "BLENDWEIGHT", .. })));
        let fields = vec![field("POSITION", 2, 0)];
        assert!(matches!(Model::parse(&skinned(20, fields, raw.clone())).unwrap().vertices(at()), Err(Error::Vertex { semantic: "POSITION", .. })));
        let fields = vec![field("POSITION", 6, 0), field("BLENDINDICES", 3, 4)];
        assert!(matches!(Model::parse(&skinned(20, fields, raw)).unwrap().vertices(at()), Err(Error::Vertex { .. })));
        let index = BufferAt::List { mesh: 0, list: BufferList::Index, buffer: 0 };
        assert!(Model::parse(&skinned(12, vec![field("POSITION", 6, 0)], vec![0; 24])).unwrap().vertices(index).is_err());
    }

    #[test]
    fn decoded_output_counts_against_the_buffer_limit() {
        // Two 20-byte vertices (40 raw bytes) give 2 * 12 + 8 * (2 + 4) = 72 output bytes.
        let fields = vec![field("POSITION", 6, 0), field("BLENDINDICES", 30, 12), field("BLENDWEIGHT", 28, 16)];
        let raw = [vertex([0.0; 3], &[0, 0, 0, 0, 255, 0, 0, 0]), vertex([0.0; 3], &[0, 0, 0, 0, 255, 0, 0, 0])].concat();
        let f = skinned(20, fields, raw);
        let small = crate::Limits::new(None).with_max_buffer_bytes(71);
        assert!(matches!(Model::parse_with(&f, small).unwrap().vertices(at()), Err(Error::TooLarge { need: 72, limit: 71 })));
        let fits = crate::Limits::new(None).with_max_buffer_bytes(72);
        assert!(Model::parse_with(&f, fits).unwrap().vertices(at()).is_ok());
    }

    #[test]
    fn index_and_weight_formats_are_the_packers() {
        assert_eq!(indices(30).map(|p| (p.slots, p.wide)), Some((4, false)));
        assert_eq!(indices(12).map(|p| (p.slots, p.wide)), Some((8, false)));
        assert_eq!(indices(14).map(|p| (p.slots, p.wide)), Some((4, true)));
        assert_eq!(indices(4).map(|p| (p.slots, p.wide)), Some((8, true)));
        assert!(indices(3).is_none() && indices(28).is_none());
        assert_eq!(wide_weights(28, 4), Some(false));
        assert_eq!(wide_weights(11, 8), Some(false));
        assert_eq!(wide_weights(11, 4), Some(true));
        assert_eq!(wide_weights(28, 8), None);
    }
}
