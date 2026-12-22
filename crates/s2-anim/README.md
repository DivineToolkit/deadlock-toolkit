# s2-anim

Compiled Source 2 animation skeletons (`vnmskel_c`) and clips (`vnmclip_c`), read the way the game's files have them and `animationsystem.dll` loads and samples them.

- `Skeleton::parse` reads `CNmSkeleton`: bones in track order with names, parents and both reference poses (`Transform`: translation, uniform scale, rotation), the low-detail bone count, bone masks with their weight lists, and the dependency hash a clip's `RED2` records.
- `Clip::parse` reads `CNmClip`: skeleton name, frame count, duration, the additive flag, one `Track` per bone (static flags, constant rotation, translation and scale ranges, read offset), the compressed pose words and per-frame offsets, events (`EventKind` for the eight classes the game uses), the sync track and root motion.
- Poses decode with the engine's arithmetic: `decode_rotation` (smallest three, 15 bits per component), `decode_value` (`u16 / 65535 * length + start`), `Clip::frame` (whole pose, track after track) and `Clip::track_frame` (one track at its read offset), `Clip::frame_time` (percentage to frame and fraction), `Clip::sample` / `sample_track` with `blend` (linear translation and scale, the engine's approximated slerp).
- `to_bytes` gives the file back byte for byte while the document is unchanged; an edited document is written in its own KV3 version and compression.
- `Limits`: the heap budget of the KV3 decoder. Missing or mistyped fields are errors naming the field; the engine would fill a schema default instead, which is not guessed here. Decoding a frame whose words the data does not hold is an error, not a read past the end.

Not in this version: writing new poses (re-encoding), clips with a model-space sampling chain, secondary animations or float channels (none in the game), and the older animations embedded in models (`ANIM`, `AGRP`, `ASEQ`).

Corpus tests (read the installed game):

```
cargo test -p s2-anim --release --test corpus -- --ignored --nocapture --test-threads 1
```
