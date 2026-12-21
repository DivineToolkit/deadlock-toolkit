# s2-model

Compiled Source 2 models (`vmdl_c`), read and written the way the game's files have them and `meshsystem.dll` loads them.

- `Model::parse` reads the container, `DATA`, `CTRL` (both mesh-entry key forms) and every mesh's `MDAT`, and fails exactly where the engine fails the load: block indices out of the table, the wrong FourCC at an index, a mesh without data or buffers, a KV3 block that does not decode.
- `Model::roles` says what each block is for; `Model::oddities` lists what the engine lets through but no game file does (a buffer pointing at the wrong kind, an unreferenced or shared block).
- Typed, read-only views over the documents: model name, flags and key-value text, the skeleton, material and body groups, LODs, animation graph and skeleton references; per mesh its buffers, scene objects with bounds and draw calls, skeleton and attachments.
- Edits that change only their leaves: an attachment's bone, offset or rotation in every `MDAT` at once (added where missing, in the saver's wire shape), a material in every draw call and material group with the reference list following, model and bone flags.
- More edits: attachments removed, weights, root-transform and ignore-rotation flags; a mesh that lacks an attachment gets all of it, so every `MDAT` stays identical. Material names are checked (a `.vmat` path, no `_c`). The key-value text can be replaced.
- `Model::camera_attachments`: the attachments `client.dll` reads for its cameras (pivots, pose sets up to the first gap, `portrait_camera`) plus the names the model's key-value text gives its scene cameras (`CitadelModelSceneData_t`) and tool cameras (`AttachmentCameraData`); a text that does not read leaves only those names out and is reported.
- Physics as a block: `set_physics` replaces the `PHYS` block or adds one just before `CTRL` and points `CTRL.embedded_physics` at it; `remove_physics` takes it out. Out and back gives the same bytes.
- `Limits`: one heap budget for every decoded document of the model (buffer listings count against what is left); a lenient mode that reads `DATA`, `CTRL` and `MDAT` blocks with empty typed arrays and writes them mended. That is a repair: the engine refuses such a block and the model does not load.
- `Model::to_bytes` keeps the bytes of every block that did not change; a changed KV3 block is written in its own version and compression with its strings in the saver's order.
- Typed vertex layouts (`VertexLayout`, DXGI `Format` with sizes) for both buffer forms, and the old `MBUF`/`TBUF` layout (`vbib`), read and written in the compiler's layout.

Feature `mesh`: buffers decoded as `meshsystem.dll` decodes them (meshopt vertex codec versions 0 and 1, index codec, ZSTD, the full-size rule) to exactly `count * size` bytes, and written back so the engine decodes them to the given bytes (`Model::buffers`, `decode_buffer`, `set_buffer`; `meshopt` has the codecs). An unchanged buffer keeps Valve's bytes. The encoders reproduce Valve's streams: vertices at the compiler's version 1, level 3 (or at a stream's own version), indices as version 1; every stream of the game re-encodes to its own bytes, and the corpus test checks both directions against the reference codec. A new element count is written to the buffer's description and to the draw calls that draw the whole buffer, and refused when a draw call draws only part of it; `check_draw_calls` checks index ranges and indices against the buffers.

Vertex attribute decoding, mesh import and physics generation are not in this version.

Corpus test (reads the installed game):

```
cargo test -p s2-model --release --test corpus -- --ignored --nocapture
cargo test -p s2-model --features mesh --release --test buffers -- --ignored --nocapture
```
