# s2-model

Compiled Source 2 models (`vmdl_c`), read and written the way the game's files have them and `meshsystem.dll` loads them.

- `Model::parse` reads the container, `DATA`, `CTRL` (both mesh-entry key forms) and every mesh's `MDAT`, and fails exactly where the engine fails the load: block indices out of the table, the wrong FourCC at an index, a mesh without data or buffers, a KV3 block that does not decode.
- `Model::roles` says what each block is for; `Model::oddities` lists what the engine lets through but no game file does (a buffer pointing at the wrong kind, an unreferenced or shared block).
- Typed, read-only views over the documents: model name, flags and key-value text, the skeleton, material and body groups, LODs, animation graph and skeleton references; per mesh its buffers, scene objects with bounds and draw calls, skeleton and attachments.
- Edits that change only their leaves: an attachment's bone, offset or rotation in every `MDAT` at once (added where missing, in the saver's wire shape), a material in every draw call and material group with the reference list following, model and bone flags.
- `Model::to_bytes` keeps the bytes of every block that did not change; a changed KV3 block is written in its own version and compression with its strings in the saver's order.

Buffer decoding, mesh import and physics generation are not in this version.

Corpus test (reads the installed game):

```
cargo test -p s2-model --release --test corpus -- --ignored --nocapture
```
