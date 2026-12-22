# s2-anim

Compiled Source 2 animation skeletons (`vnmskel_c`) and clips (`vnmclip_c`), read the way the game's files have them and `animationsystem.dll` loads them.

- `Skeleton::parse` reads `CNmSkeleton`: bones in track order with names, parents and both reference poses (`Transform`: translation, uniform scale, rotation), the low-detail bone count, bone masks with their weight lists, and the dependency hash a clip's `RED2` records.
- `Skeleton::to_bytes` gives the file back byte for byte while the document is unchanged; an edited document is written in its own KV3 version and compression.
- `Limits`: the heap budget of the KV3 decoder. Missing or mistyped fields are errors naming the field; the engine would fill a schema default instead, which is not guessed here.

Corpus test (reads the installed game):

```
cargo test -p s2-anim --release --test corpus -- --ignored --nocapture --test-threads 1
```
