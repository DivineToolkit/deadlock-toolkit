# s2-anim

Compiled Source 2 animation skeletons (`vnmskel_c`) and clips (`vnmclip_c`), read the way the game's files have them and `animationsystem.dll` loads and samples them.

- `Skeleton::parse` reads `CNmSkeleton`: bones in track order with names, parents and both reference poses (`Transform`: translation, uniform scale, rotation), the low-detail bone count, bone masks with their weight lists, and the dependency hash a clip's `RED2` records.
- `Clip::parse` reads `CNmClip`: skeleton name, frame count, duration, the additive flag, one `Track` per bone (static flags, constant rotation, translation and scale ranges, read offset), the compressed pose words and per-frame offsets, events (`EventKind` for the eight classes the game uses), the sync track and root motion.
- Poses decode with the engine's arithmetic: `decode_rotation` (smallest three, 15 bits per component), `decode_value` (`u16 / 65535 * length + start`), `Clip::frame` (whole pose, track after track) and `Clip::track_frame` (one track at its read offset), `Clip::frame_time` (percentage to frame and fraction), `Clip::sample` / `sample_track` with `blend` (linear translation and scale, the engine's approximated slerp).
- `to_bytes` rebuilds `DATA` from the typed values in the saver's key order and wire shape (resource flags on `m_skeleton`, `m_hParticleSystem` and mask skeleton names; unsigned 0 and 1 as signed constants when `RED2` shows the older saver); `RERL` and `RED2` keep their bytes. Every game skeleton and clip comes back byte for byte. Kept as stored, not typed: legacy events' `m_KV` tables, members of event classes no game clip uses, and the arrays empty in every game file (`m_secondaryAnimations`, `m_floatChannelData`, `m_modelSpaceSamplingChain`, `m_modelSpaceBoneSamplingIndices`, `m_secondarySkeletons`, `m_floatChannelSets`).
- Writing poses as `resourcecompiler.dll` compiles them: `encode_rotation` (drop the largest component, `roundf((c + 1/sqrt(2)) * 23169.768)`), `encode_value` (`(int)((x - start) / length * 65535 + 0.5)`), `compress` (rotation static within 0.01 degrees of frame 0, translation and scale static under 1e-4, ranges from the smallest value with length largest minus smallest, 0.1 for flat axes), `encode_frames`. `Clip::set_poses` / `set_poses_with` replace the poses (a rotation equal to the stored one keeps its words), `set_duration`, `set_additive`, `events_mut`, `set_sync_track`, `set_root_motion`; `Clip::check` tests what the engine reads without bounds before every write. `Clip::from_poses` builds a new clip for a skeleton with a template clip's `RERL`/`RED2`. Poses must be finite with unit rotations (the compiler's tolerance, 1e-6).
- Additive clips: the engine composes `base * delta` for rotation and `base + delta` for translation and scale (`CNmAdditiveBlendTask`, `sub_18043A540`), so an unscaled additive bone stores scale 0; `additive_delta` makes such a pose.
- Skeletons are checked so callers can chain poses: every parent comes before its bone, the low-detail count and gameplay bones lie within the bones. `Skeleton::track_order` maps bone names (without case) to tracks.
- `Limits`: the heap budget of the KV3 decoder. Missing or mistyped fields are errors naming the field; the engine would fill a schema default instead, which is not guessed here. Decoding a frame whose words the data does not hold is an error, not a read past the end.

Not in this version: clips with a model-space sampling chain, secondary animations or float channels (none in the game), root motion derived from poses (the caller gives it), and the older animations embedded in models (`ANIM`, `AGRP`, `ASEQ`).

Corpus tests (read the installed game):

```
cargo test -p s2-anim --release --test corpus -- --ignored --nocapture --test-threads 1
cargo test -p s2-anim --release --test write -- --ignored --nocapture --test-threads 1
```
