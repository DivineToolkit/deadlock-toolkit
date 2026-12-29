# deadlock-toolkit

Rust crates for Deadlock and Source 2 files. Licensed under Apache-2.0 (see `LICENSE` and `NOTICE`).

- `s2-vpk`: read and write VPK archives.
- `s2-kv3`: read and write binary KeyValues3 (v4 and v5), byte-exact, with edits by path.
- `s2-kv1`: read and write Valve's text KeyValues (KV1) byte for byte, with edits that keep the layout; evaluate `[$X]` conditions as the engine does.
- `s2-loc`: read localization files the way the engine's localizer does (its own reader, not KeyValues) and edit token values byte for byte.
- `s2-resource`: read and write the container around every compiled (`*_c`) file; with the `kv3` feature, read its DATA block as KeyValues3.
- `s2-texture`: read and write compiled textures (`vtex_c`) byte for byte; decode to RGBA and rebuild mips (features `decode`, `encode`); read sprite sheets and pick a sequence's frames at a phase as the engine does.
- `s2-panorama`: read and write compiled Panorama UI files (styles, layouts, vector images, scripts) byte for byte: the DATA parts, the image table kept in step with `RERL`, links to other files, SVG and script text, and style text (a scan that refuses what drops the whole stylesheet in game, span edits, value checks, and the engine's define replacement over the styles a layout loads); with feature `layout`, the layout tree and indexes of images, tokens and includes over a set of files.
- `s2-sound`: read and write compiled sounds (`vsnd_c`) and sound events (`vsndevts_c`) byte for byte; replace a sound's MP3 or PCM stream with the header and envelope the compiler writes; event edits and the engine's event name hash; MP3 decoding behind the `decode` feature.
- `s2-model`: read and write compiled models (`vmdl_c`) byte for byte: the block map with the engine's load checks, typed views of the model and its meshes, attachment, material and flag edits that change only their leaves.
- `s2-particle`: read and write compiled particle systems (`vpcf_c`) byte for byte, with their format version, function lists and references; the engine's particle class table, a schema-checked typed view and defaults (feature `schema`).
- `s2-particle-sim`: play a particle system by the engine's own rules on the CPU: ids, random draws, time steps, particle classes, and the sprites to draw each frame; names every class and value kind it cannot run.
- `s2-anim`: read and write compiled animation skeletons (`vnmskel_c`) and clips (`vnmclip_c`) byte for byte; decode and encode poses as the engine and compiler do; read the animations a model embeds.
- `s2-material`: read and write compiled materials (`vmat_c`) byte for byte; edit values, params and texture references as the material compiler writes them; with the `shader` feature, read what a shader declares from its `.vcs` files.
- `dl-game`: find the Deadlock install, its build and its addon slots; the search paths `gameinfo.gi` mounts, in the engine's order.
- `dl-data`: facts about the shipped game that change with patches (paths, templates, donors, key names), one entry per range of builds.
- `s2-testkit`: corpus tests over the installed game (not published).

Dependencies keep their own licences. They are permissive except the MP3 decoder behind the `decode` feature of `s2-sound` (`symphonia-bundle-mp3`, `symphonia-core`, `symphonia-metadata`), which is MPL-2.0.

Building on Windows needs the Visual Studio C++ Build Tools: they link, and `lz4-sys` and `zstd-sys` compile C code with them.

Corpus tests are `#[ignore]` and read the game at run time: `cargo test --workspace --all-features -- --ignored`, with `DEADLOCK_GAME_DIR` set to the install root or to a Steam folder (a set but wrong path fails the test); when it is unset, the install is discovered.
