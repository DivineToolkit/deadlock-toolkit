//! Draw calls resolved against their buffers, with what decides whether the game draws them.
//!
//! A mesh is drawn at LOD `n` when bit `n` of its `m_refLODGroupMasks` entry is set and its `m_refMeshGroupMasks`
//! entry shares a bit with the body group mask: `scenesystem.dll` `sub_18007EFA0` (`GeneratePrimitives`) tests both for
//! the main view, at 0x18007F3BE and 0x18007F3A8. The masks are taken by the mesh's place in `CTRL`, which equals
//! `m_nMeshIndex` in every game file.

use s2_kv3::NodeRef;

use crate::budget::Budget;
use crate::buffer::bound;
use crate::error::{Error, Result};
use crate::kv;
use crate::model::{BufferAt, BufferList, Model};

/// One draw call with its buffers and visibility masks.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Draw {
    /// Mesh, scene object and draw call positions.
    pub mesh: usize,
    pub object: usize,
    pub draw: usize,
    /// `m_material`, a `.vmat` path.
    pub material: String,
    /// `m_nPrimitiveType` (`RENDER_PRIM_TRIANGLES` in every game file).
    pub primitive: String,
    /// The vertex buffers it binds.
    pub vertex_buffers: Vec<BufferAt>,
    pub index_buffer: BufferAt,
    /// Bytes per index: 2 or 4.
    pub index_size: u32,
    pub base_vertex: u32,
    pub vertex_count: u32,
    pub start_index: u32,
    pub index_count: u32,
    /// `m_bUseCompressedNormalTangent`: set on every draw call of a buffer whose `NORMAL` is the packed frame. A draw
    /// call with `m_nFlags` (none in the game's files) takes all its flags from that member and none from the `m_b...`
    /// ones, as `meshsystem.dll` `sub_180049660` does.
    pub compressed_normal_tangent: bool,
    /// `m_bOnlyShadow`: drawn into shadows only. No game file sets it, and `m_nFlags` cannot. The loader makes it flag
    /// 0x100, which `scenesystem.dll` excludes from every view but a shadow view (`sub_1800370F0` sets the excluded
    /// flags, `sub_180040FF0` skips the draw call; `sub_18007EFA0` does both for the main view).
    pub only_shadow: bool,
    /// The mesh's `m_refLODGroupMasks` entry: bit `n` for LOD `n`.
    pub lod_mask: u64,
    /// The mesh's `m_refMeshGroupMasks` entry.
    pub mesh_group_mask: u64,
}

impl Draw {
    /// Whether the game draws this at LOD `lod` with the body group mask `mesh_groups`.
    pub fn drawn(&self, lod: u32, mesh_groups: u64) -> bool {
        lod < 64 && self.lod_mask >> lod & 1 == 1 && self.mesh_group_mask & mesh_groups != 0
    }
}

impl Model<'_> {
    /// `m_nDefaultMeshGroupMask`: the body groups a model shows until something sets others.
    pub fn default_mesh_groups(&self) -> Result<u64> {
        self.body_groups()?.default_mask.ok_or(Error::Field { index: self.data.index, path: "m_nDefaultMeshGroupMask".into(), want: "an integer" })
    }

    /// Every draw call of every mesh, its buffers resolved; a draw call binding a buffer the mesh lacks, a range
    /// outside the index buffer or a mesh without masks is an error.
    pub fn draws(&self) -> Result<Vec<Draw>> {
        let lods = self.lods()?.mesh_masks;
        let groups = self.body_groups()?.mesh_masks;
        let mut out = Vec::new();
        for (mesh, m) in self.meshes().enumerate() {
            let need = |v: &Vec<u64>, path: &str| {
                v.get(mesh).copied().ok_or(Error::Field { index: self.data.index, path: format!("{path}[{mesh}]"), want: "an integer" })
            };
            let (lod_mask, mesh_group_mask) = (need(&lods, "m_refLODGroupMasks")?, need(&groups, "m_refMeshGroupMasks")?);
            let old = m.entry().vbib_block >= 0;
            let infos = self.mesh_infos(mesh)?;
            let doc = m.document();
            for (object, so) in m.scene_objects()?.into_iter().enumerate() {
                for (draw, dc) in so.draw_calls.into_iter().enumerate() {
                    let bad = |reason: &'static str| Error::DrawCall { mesh, object, draw, reason };
                    let find = |index: bool, h: u64| bound(old, mesh, index, h).and_then(|at| infos.iter().find(|b| b.at == at));
                    let vertex_buffers = dc
                        .vertex_buffers
                        .iter()
                        .map(|&h| find(false, h).map(|b| b.at))
                        .collect::<Option<Vec<_>>>()
                        .ok_or(bad("binds a vertex buffer that does not exist"))?;
                    let ib = find(true, dc.index_buffer).ok_or(bad("binds an index buffer that does not exist"))?;
                    if ib.stride != 2 && ib.stride != 4 {
                        return Err(bad("its index buffer has an element size other than 2 or 4"));
                    }
                    let u = |v: i64| u32::try_from(v).map_err(|_| bad("a negative or too large start, count or base vertex"));
                    let (start_index, index_count) = (u(dc.start_index)?, u(dc.index_count)?);
                    if u64::from(start_index) + u64::from(index_count) > u64::from(ib.count) {
                        return Err(bad("its index range runs past its index buffer"));
                    }
                    let at = s2_kv3::Path::root().key("m_sceneObjects").index(object).key("m_drawCalls").index(draw);
                    let member = |key: &str| doc.get(&at.clone().key(key));
                    let flag = |key: &str| member(key).and_then(|n| n.as_bool()).unwrap_or(false);
                    let (compressed_normal_tangent, only_shadow) = match member("m_nFlags") {
                        Some(n) => (compressed_flag(n), false),
                        None => (flag("m_bUseCompressedNormalTangent"), flag("m_bOnlyShadow")),
                    };
                    out.push(Draw {
                        mesh,
                        object,
                        draw,
                        material: dc.material,
                        primitive: dc.primitive,
                        vertex_buffers,
                        index_buffer: ib.at,
                        index_size: ib.stride,
                        base_vertex: u(dc.base_vertex)?,
                        vertex_count: u(dc.vertex_count)?,
                        start_index,
                        index_count,
                        compressed_normal_tangent,
                        only_shadow,
                        lod_mask,
                        mesh_group_mask,
                    });
                }
            }
        }
        Ok(out)
    }

    /// The draws the game shows at LOD 0 with the default body groups, those for shadows only left out.
    pub fn default_draws(&self) -> Result<Vec<Draw>> {
        let groups = self.default_mesh_groups()?;
        Ok(self.draws()?.into_iter().filter(|d| d.drawn(0, groups) && !d.only_shadow).collect())
    }

    /// A triangle-list draw call's triangles as vertex indices into its vertex buffers, base vertex added; every
    /// index must lie in each bound vertex buffer. The output counts against the buffer limit. Each call decodes the
    /// whole index buffer again; [`Model::parts`] decodes each buffer once for all its draw calls.
    pub fn triangles(&self, d: &Draw) -> Result<Vec<[u32; 3]>> {
        d.check_list()?;
        Budget::new(self.limits.buffer_limit()).charge(d.triangle_bytes())?;
        let infos = self.mesh_infos(d.mesh)?;
        let mut vertices = u64::MAX;
        for at in &d.vertex_buffers {
            vertices = vertices.min(u64::from(infos.iter().find(|b| b.at == *at).ok_or(Error::NoBuffer(*at))?.count));
        }
        d.triangles_in(&self.decode_buffer(d.index_buffer)?, vertices)
    }
}

// Whether `m_nFlags` sets the compressed frame, as `sub_180078C90` reads it: one flag's name, or a number's bit 1.
fn compressed_flag(n: NodeRef<'_>) -> bool {
    if let Some(name) = kv::str_of(n) {
        return name == "MESH_DRAW_FLAGS_USE_COMPRESSED_NORMAL_TANGENT";
    }
    let whole = || n.as_f64().filter(|d| d.abs() < 2_147_483_648.0).map(|d| d as i64 as u64);
    n.as_u64().or_else(|| kv::int(n).map(|i| i as u64)).or_else(whole).is_some_and(|v| v & 2 != 0)
}

impl Draw {
    pub(crate) fn bad(&self, reason: &'static str) -> Error {
        Error::DrawCall { mesh: self.mesh, object: self.object, draw: self.draw, reason }
    }

    // Whether its mesh is one of `meshes` and its buffers are that mesh's vertex and index buffers.
    pub(crate) fn check_buffers(&self, meshes: usize) -> Result<()> {
        if self.mesh >= meshes {
            return Err(self.bad("names a mesh that does not exist"));
        }
        let own = |at: BufferAt, want: bool| match at {
            BufferAt::List { mesh, list, .. } => mesh == self.mesh && list == if want { BufferList::Index } else { BufferList::Vertex },
            BufferAt::Vbib { mesh, index, .. } => mesh == self.mesh && index == want,
            BufferAt::ToolsVbib { .. } => false,
        };
        if !self.vertex_buffers.iter().all(|&at| own(at, false)) {
            return Err(self.bad("binds something other than a vertex buffer of its mesh"));
        }
        if !own(self.index_buffer, true) {
            return Err(self.bad("binds something other than an index buffer of its mesh"));
        }
        Ok(())
    }

    // Decoded bytes of its triangles.
    pub(crate) fn triangle_bytes(&self) -> u64 {
        u64::from(self.index_count) * 4
    }

    // Whether it draws whole triangles from 2- or 4-byte indices; a caller may have edited it.
    pub(crate) fn check_list(&self) -> Result<()> {
        if self.primitive != "RENDER_PRIM_TRIANGLES" {
            return Err(self.bad("is not a triangle list"));
        }
        if !self.index_count.is_multiple_of(3) {
            return Err(self.bad("its index count is not a whole number of triangles"));
        }
        if self.index_size != 2 && self.index_size != 4 {
            return Err(self.bad("its index size is not 2 or 4"));
        }
        Ok(())
    }

    // Its triangles from the decoded index buffer; `vertices` is the smallest count of its vertex buffers.
    pub(crate) fn triangles_in(&self, raw: &[u8], vertices: u64) -> Result<Vec<[u32; 3]>> {
        let (d, bad) = (self, |reason| self.bad(reason));
        let size = d.index_size as usize;
        let (s, n) = (d.start_index as usize, d.index_count as usize);
        let range = s.checked_mul(size).zip(s.checked_add(n).and_then(|e| e.checked_mul(size)));
        let drawn = range.and_then(|(a, b)| raw.get(a..b)).ok_or(bad("its index range runs past its index buffer"))?;
        let index = |c: &[u8]| if size == 2 { u64::from(u16::from_le_bytes([c[0], c[1]])) } else { u64::from(u32::from_le_bytes([c[0], c[1], c[2], c[3]])) };
        let mut out = Vec::new();
        out.try_reserve_exact(n / 3).map_err(|_| Error::TooLarge { need: d.triangle_bytes(), limit: isize::MAX as u64 })?;
        let mut tri = [0u32; 3];
        for (k, c) in drawn.chunks_exact(size).enumerate() {
            let v = index(c) + u64::from(d.base_vertex);
            if v >= vertices {
                return Err(bad("it draws an index past its vertex buffer"));
            }
            // Below `vertices`, a 32-bit count.
            tri[k % 3] = v as u32;
            if k % 3 == 2 {
                out.push(tri);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use s2_kv3::{Number, Path, Value, Version};

    use super::*;
    use crate::testutil::{two_meshes, MAT};

    fn set(m: &mut Model<'_>, mdat: usize, key: &str, v: i64) {
        let p: Path = format!("m_sceneObjects[0].m_drawCalls[0].{key}").parse().unwrap();
        m.mdats[mdat].doc_mut().set_number(&p, Number::Int(v)).unwrap();
    }

    #[test]
    fn draws_resolve_their_buffers_and_masks() {
        let f = two_meshes(Version::V5);
        let m = Model::parse(&f).unwrap();
        let d = m.draws().unwrap();
        assert_eq!(d.len(), 2);
        assert_eq!((d[1].mesh, d[1].material.as_str(), d[1].index_size, d[1].index_count), (1, MAT, 2, 3));
        assert_eq!(d[1].vertex_buffers, [BufferAt::List { mesh: 1, list: BufferList::Vertex, buffer: 0 }]);
        assert_eq!(d[0].index_buffer, BufferAt::List { mesh: 0, list: BufferList::Index, buffer: 0 });
        assert_eq!((d[0].lod_mask, d[0].mesh_group_mask, d[0].compressed_normal_tangent), (1, u64::MAX, false));
        assert!(d[0].drawn(0, 1) && !d[0].drawn(1, u64::MAX) && !d[0].drawn(0, 0) && !d[0].drawn(64, u64::MAX));
        assert_eq!(m.default_mesh_groups().unwrap(), u64::MAX);
        assert_eq!(m.default_draws().unwrap().len(), 2);
        assert_eq!(m.triangles(&d[0]).unwrap(), [[0, 1, 2]]);
    }

    #[test]
    fn a_shadow_only_draw_is_marked_and_not_shown() {
        let f = two_meshes(Version::V5);
        let mut m = Model::parse(&f).unwrap();
        let on = s2_kv3::Node::from_value(&s2_kv3::Value::Bool(true), Version::V5).unwrap();
        m.mdats[1].doc_mut().insert_member(&"m_sceneObjects[0].m_drawCalls[0]".parse().unwrap(), "m_bOnlyShadow", on).unwrap();
        let d = m.draws().unwrap();
        assert_eq!((d[0].only_shadow, d[1].only_shadow), (false, true));
        assert_eq!(m.default_draws().unwrap(), d[..1]);
    }

    #[test]
    fn a_flags_member_replaces_the_bool_members() {
        let f = two_meshes(Version::V5);
        // `MESH_DRAW_FLAGS_*` numbers: bit 1 is the compressed frame. None gives the shadow-only flag, 0x100 included.
        let name = |s: &str| Value::String(s.into());
        let cases = [
            (Value::Int(2), true),
            (Value::UInt(0x103), true),
            (Value::Int(-1), true),
            (Value::Double(6.0), true),
            (name("MESH_DRAW_FLAGS_USE_COMPRESSED_NORMAL_TANGENT"), true),
            (Value::Int(1), false),
            (Value::UInt(0x100), false),
            (Value::Bool(true), false),
            (Value::Null, false),
            (name("MESH_DRAW_FLAGS_NONE"), false),
            (name("mesh_draw_flags_use_compressed_normal_tangent"), false),
        ];
        for (value, compressed) in cases {
            let mut m = Model::parse(&f).unwrap();
            for (key, v) in [("m_bOnlyShadow", &Value::Bool(true)), ("m_bUseCompressedNormalTangent", &Value::Bool(!compressed)), ("m_nFlags", &value)] {
                let node = s2_kv3::Node::from_value(v, Version::V5).unwrap();
                m.mdats[0].doc_mut().insert_member(&"m_sceneObjects[0].m_drawCalls[0]".parse().unwrap(), key, node).unwrap();
            }
            let d = &m.draws().unwrap()[0];
            assert_eq!((d.compressed_normal_tangent, d.only_shadow), (compressed, false), "{value:?}");
        }
    }

    #[test]
    fn bad_ranges_and_indices_are_errors() {
        let f = two_meshes(Version::V5);
        let mut m = Model::parse(&f).unwrap();
        set(&mut m, 0, "m_nBaseVertex", 1);
        let d = m.draws().unwrap();
        assert_eq!(d[0].base_vertex, 1);
        assert!(matches!(m.triangles(&d[0]), Err(Error::DrawCall { reason: "it draws an index past its vertex buffer", .. })));
        set(&mut m, 0, "m_nStartIndex", 1);
        assert!(matches!(m.draws(), Err(Error::DrawCall { mesh: 0, .. })));
        set(&mut m, 0, "m_nStartIndex", -1);
        assert!(m.draws().is_err());
        let mut m = Model::parse(&f).unwrap();
        set(&mut m, 1, "m_nIndexCount", 2);
        let d = m.draws().unwrap();
        assert!(matches!(m.triangles(&d[1]), Err(Error::DrawCall { reason: "its index count is not a whole number of triangles", .. })));
        let mut odd = d[0].clone();
        odd.primitive = "RENDER_PRIM_LINES".into();
        assert!(m.triangles(&odd).is_err());
        for size in [0, 1, 3, 8] {
            let mut edited = d[0].clone();
            (edited.index_size, edited.base_vertex) = (size, 0);
            assert!(matches!(m.triangles(&edited), Err(Error::DrawCall { reason: "its index size is not 2 or 4", .. })), "{size}");
        }
        let small = crate::Limits::new(None).with_max_buffer_bytes(11);
        let m = Model::parse_with(&f, small).unwrap();
        assert!(matches!(m.triangles(&d[0]), Err(Error::TooLarge { need: 12, limit: 11 })));
    }
}
